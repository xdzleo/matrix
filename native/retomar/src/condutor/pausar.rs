//! O JOGO PAUSADO COM TUDO NO LUGAR: nada sai da placa nem da RAM, e por isso ir e voltar é quase na hora. Serve quando
//! ele e o próximo cabem juntos. É a mesma parada de `guardar`, entre dois quadros e com a placa à toa; se depois faltar
//! lugar, `guardar` continua daqui, sem precisar parar o jogo de novo.
use crate::{erro, falta, jogo::*, placa, ponte::*, Erro, R};
use std::{sync::atomic::Ordering::*, time::Instant};

/// Em MB: o que ele ocupa na placa e na RAM, a RAM livre no PC, e o tamanho da placa.
pub struct Feito { pub vram: u64, pub ram: u64, pub livre: u64, pub cabem: u64, pub total: f64 }

pub fn pausar(pid: u32, nasc: u64) -> R<Feito> {
    let t = Instant::now();
    let j = Jogo::achar(pid, nasc)?;
    // Medido andando: parado, o contador do Windows pode demorar a responder por ele.
    let (vram, cabem) = placa::ocupa(pid);
    let ram = j.na_ram();
    parar(&j)?;
    j.pede(cmd::GUARDADO)?;
    if !j.congelar() { eprintln!("o Windows não suspendeu o jogo; ele continua parado pela peça"); }
    Ok(Feito { vram, ram, livre: (livre() * 1024.0) as u64, cabem, total: t.elapsed().as_secs_f64() })
}
/// Prepara e para. Com erro, o jogo segue andando como estava.
pub fn parar(j: &Jogo) -> R<()> {
    j.me_apresento()?;
    j.pede(cmd::PREPARAR)?;
    if j.p().falhas.load(SeqCst) != 0 { return falta(erro::SEM_PECA, "a peça não se preparou"); }
    j.pede(cmd::PARAR)?;
    if j.p().parado.load(SeqCst) == 0 {
        let m = j.p().motivo.load(SeqCst);
        return Err(Erro { codigo: erro::NAO_PAROU + m, texto: format!("o jogo não parou, motivo {m}") });
    }
    Ok(())
}
/// Quem já estava parado volta a ouvir: este condutor passa a ser o dele.
pub fn assumir(j: &Jogo) -> R<()> {
    j.me_apresento()?;
    if !j.descongelar() { return falta(erro::SEM_PECA, "o Windows não soltou o jogo"); }
    j.pede(cmd::CHEGUEI)
}
pub fn soltar(pid: u32, nasc: u64) -> R<f64> {
    let t = Instant::now();
    let j = Jogo::achar(pid, nasc)?;
    if j.p().parado.load(SeqCst) == 0 { return falta(erro::NAO_GUARDADO, "o jogo não está pausado"); }
    // A memória dele está no arquivo: solto assim, ele andaria sobre páginas vazias.
    if j.p().sem_volta.load(SeqCst) != 0 { return falta(erro::DISCO, "ele está no SSD, e não pausado"); }
    assumir(&j)?;
    j.seguir()?;
    Ok(t.elapsed().as_secs_f64())
}
