//! VÁRIAS PARTES DO REPACK LADO A LADO, cada uma num desempacotador só dela.
//!
//! POR QUÊ: cada `fg-NN.bin` é um arquivo FreeArc completo, e o `unarc.dll` abre um de cada vez. Por
//! dentro, a corrente (srep, lolz, magic2...) tem sempre uma etapa de um núcleo só segurando as
//! outras: num processador de 8 núcleos, a maior parte ficava parada esperando.
//!
//! POR QUE PROCESSOS, E NÃO LINHAS: o `unarc.dll` guarda o estado em variáveis globais e a função de
//! aviso dele não diz de quem é o aviso. Este processo então abre cópias de si mesmo, uma por parte.
//! Elas já nascem elevadas (o aviso do UAC continua sendo um só), morrem junto com este (o job de
//! `kill_children_on_exit`) e contam o andamento pela saída padrão, que aqui vira uma conta só.
//!
//! CADA FAIXA TEM A SUA PASTA DE FERRAMENTAS E DE TRABALHO (`--lane`): os descompactadores externos
//! gravam temporários de nome fixo na pasta em que estão. E tem a sua faixa de números nas pontes
//! (ver `cls_shim::use_lane`).
//!
//! A MAIS DEMORADA PRIMEIRO: com ela por último, as outras faixas ficariam vazias esperando. Quem
//! sabe a demora é quem leu o índice das partes, e manda a ordem em `--order`; sem ela, vale o
//! tamanho, que erra com o áudio (uma parte de 0,8 GB leva mais que uma de 2 GB).

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;

/// A pasta das ferramentas (onde está o `unarc.dll`) e a de trabalho de uma faixa.
#[derive(Clone)]
pub struct Lane {
    pub dll: String,
    pub temp: String,
}

enum Heard {
    Line(usize, String),
    Ended { lane: usize, archive: usize, ok: bool },
}

/// A ordem de começar: da maior para a menor; no empate, a do repack.
pub fn largest_first(sizes: &[u64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
    order
}

/// A ordem de `--order 2,0,1`; `None` se não é cada parte uma vez.
pub fn asked_order(text: &str, archives: usize) -> Option<Vec<usize>> {
    let order: Vec<usize> = text.split(',').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.into_iter().eq(0..archives).then_some(order)
}

/// O número depois de `"campo":` numa linha escrita por este mesmo programa.
fn number(line: &str, field: &str) -> Option<u64> {
    let start = line.find(&format!("\"{field}\":"))? + field.len() + 3;
    let digits: String = line[start..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn is_event(line: &str, name: &str) -> bool {
    line.starts_with(&format!("{{\"event\":\"{name}\""))
}

#[repr(C)]
#[derive(Default)]
struct MemoryStatus {
    length: u32,
    load: u32,
    total: u64,
    free: u64,
    rest: [u64; 5],
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
}

/// Memória livre para começar mais uma parte ao lado das que já andam. Alguns descompactadores
/// (o `lolz` com dicionário grande) pedem vários GB, e o que sobra muda no caminho: por isso a
/// conta é feita na hora, e não uma vez no começo.
const FREE_FOR_ONE_MORE: u64 = 6 << 30;

fn enough_memory() -> bool {
    let mut status = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut status) != 0 && status.free >= FREE_FOR_ONE_MORE }
}

/// Entre começar uma parte e a seguinte: o tempo de a primeira mostrar quanta memória pede.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Desempacota tudo; `one_at_a_time` diz, a cada parte por começar, se há um jogo aberto (aí só uma
/// faixa trabalha). O erro já foi contado pelo filho que falhou.
pub fn run(dest: &str, lanes: &[Lane], archives: &[String], order: Option<&str>, one_at_a_time: impl Fn() -> bool) -> bool {
    let Ok(me) = std::env::current_exe() else { crate::fail("não achei o próprio programa") };
    let sizes: Vec<u64> = archives.iter().map(|a| std::fs::metadata(a).map_or(0, |m| m.len())).collect();
    let grand: u64 = sizes.iter().sum();
    let mut waiting: std::collections::VecDeque<usize> =
        order.and_then(|o| asked_order(o, archives.len())).unwrap_or_else(|| largest_first(&sizes)).into();
    let mut free: Vec<usize> = (0..lanes.len()).rev().collect();
    let mut read = vec![0u64; archives.len()];
    let mut running = 0usize;
    let mut last = std::time::Instant::now();
    let mut started: Option<std::time::Instant> = None;
    let (tx, rx) = mpsc::channel();
    loop {
        while !waiting.is_empty() && !free.is_empty() && (running == 0 || started.is_none_or(|s| s.elapsed() >= SETTLE) && !one_at_a_time() && enough_memory()) {
            let (Some(lane), Some(archive)) = (free.pop(), waiting.pop_front()) else { break };
            crate::emit(&format!(
                r#"{{"event":"archive","index":{archive},"path":"{}"}}"#,
                crate::json_escape(&archives[archive])
            ));
            let child = Command::new(&me)
                .args(["--dll", &lanes[lane].dll, "--dest", dest, "--temp", &lanes[lane].temp, "--number", &lane.to_string()])
                .arg(&archives[archive])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = child else { crate::fail("não consegui abrir mais um desempacotador") };
            running += 1;
            started = Some(std::time::Instant::now());
            let tx = tx.clone();
            std::thread::spawn(move || {
                if let Some(out) = child.stdout.take() {
                    // Bytes, e não texto: um nome fora do UTF-8 não pode encerrar a leitura.
                    for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                        let _ = tx.send(Heard::Line(archive, String::from_utf8_lossy(&line).trim_end().to_string()));
                    }
                }
                let ok = child.wait().is_ok_and(|s| s.success());
                let _ = tx.send(Heard::Ended { lane, archive, ok });
            });
        }
        if running == 0 {
            return true;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(Heard::Line(archive, line)) => {
                if is_event(&line, "progress") {
                    read[archive] = number(&line, "read").unwrap_or(0).min(sizes[archive]);
                    if last.elapsed().as_millis() >= 250 {
                        last = std::time::Instant::now();
                        progress(&read, grand, archive);
                    }
                } else if is_event(&line, "total") {
                    crate::emit(&format!(r#"{{"event":"total","index":{archive},"bytes":{}}}"#, number(&line, "bytes").unwrap_or(0)));
                } else if !["start", "archive", "archive_done", "done"].iter().any(|e| is_event(&line, e)) && line.starts_with('{') {
                    crate::emit(&line);
                }
            }
            Ok(Heard::Ended { archive, ok: false, .. }) => {
                // As outras faixas morrem com este processo, pelo job.
                crate::fail(&format!("{} não terminou", archives[archive]));
            }
            Ok(Heard::Ended { lane, archive, ok: true }) => {
                running -= 1;
                free.push(lane);
                read[archive] = sizes[archive];
                crate::emit(&format!(r#"{{"event":"archive_done","index":{archive}}}"#));
                progress(&read, grand, archive);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// O total da fila, e a posição dentro da parte que acabou de andar.
fn progress(read: &[u64], grand: u64, archive: usize) {
    crate::emit(&format!(
        r#"{{"event":"progress","read":{},"total":{grand},"index":{archive},"inside":{}}}"#,
        read.iter().sum::<u64>(),
        read[archive]
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maior_comeca_primeiro() {
        assert_eq!(largest_first(&[20, 5, 90, 20]), [2, 0, 3, 1]);
    }

    #[test]
    fn a_ordem_pedida_so_vale_inteira() {
        assert_eq!(asked_order("2,0,1", 3), Some(vec![2, 0, 1]));
        for errada in ["", "0,1", "0,1,1", "0,1,3", "0,1,2,3", "a,b,c"] {
            assert_eq!(asked_order(errada, 3), None, "{errada}");
        }
    }

    #[test]
    fn o_numero_sai_da_linha() {
        assert_eq!(number(r#"{"event":"progress","read":838747378,"total":9}"#, "read"), Some(838_747_378));
        assert_eq!(number(r#"{"event":"done","code":0}"#, "read"), None);
        assert!(is_event(r#"{"event":"archive_done","index":1}"#, "archive_done"));
        assert!(!is_event(r#"{"event":"archive_done","index":1}"#, "archive"));
    }
}
