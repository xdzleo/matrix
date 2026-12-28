//! A régua do som: os dois caminhos de hoje (XAudio2 nos botões, `cpal` na música e nos vídeos)
//! contra o `IAudioClient3`, no modo compartilhado e com o menor período que a placa aceita.
//! Só silêncio sai daqui. Existe para a pergunta poder ser refeita noutra placa de som.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

const ABERTURAS: usize = 10;
const TOCANDO: Duration = Duration::from_secs(5);

fn ms(d: Duration) -> f64 { d.as_secs_f64() * 1e3 }
fn resumo(nome: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    println!("  {nome}: mediana {:.2} ms, pior {:.2} ms ({} rodadas)", v[v.len() / 2], v[v.len() - 1], v.len());
}
/// O processador gasto pelo processo inteiro, em milhões de ciclos por segundo.
fn gasto(f: impl FnOnce()) -> f64 {
    let ciclos = || { let mut c = 0; unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut c).unwrap(); } c };
    let (a, t) = (ciclos(), Instant::now());
    f();
    (ciclos() - a) as f64 / 1e6 / t.elapsed().as_secs_f64()
}

struct Direto { cliente: IAudioClient3, saida: IAudioRenderClient, relogio: IAudioClock, sinal: HANDLE, cabem: u32, taxa: u32, canais: usize }
impl Drop for Direto { fn drop(&mut self) { unsafe { let _ = self.cliente.Stop(); let _ = CloseHandle(self.sinal); } } }
/// (padrão, passo, menor, maior), em quadros, e a taxa.
unsafe fn cliente() -> windows::core::Result<(IAudioClient3, *mut WAVEFORMATEX, [u32; 4])> {
    let lista: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let c: IAudioClient3 = lista.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
    let formato = c.GetMixFormat()?;
    let mut p = [0u32; 4];
    let [a, b, d, e] = &mut p;
    c.GetSharedModeEnginePeriod(formato, a, b, d, e)?;
    Ok((c, formato, p))
}
unsafe fn abrir(periodo: Option<u32>) -> windows::core::Result<Direto> {
    let (cliente, formato, p) = cliente()?;
    cliente.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, periodo.unwrap_or(p[2]), formato, None)?;
    let (taxa, canais) = ((*formato).nSamplesPerSec, (*formato).nChannels as usize);
    CoTaskMemFree(Some(formato.cast()));
    let sinal = CreateEventW(None, false, false, None)?;
    cliente.SetEventHandle(sinal)?;
    let d = Direto { saida: cliente.GetService()?, relogio: cliente.GetService()?, cabem: cliente.GetBufferSize()?, cliente, sinal, taxa, canais };
    d.saida.GetBuffer(d.cabem)?;
    d.saida.ReleaseBuffer(d.cabem, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
    d.cliente.Start()?;
    Ok(d)
}

#[test]
#[ignore = "mede o som, em silêncio: perto de um minuto"]
fn quanto_cada_caminho_de_som_atrasa() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let (_, formato, p) = cliente().expect("a placa de som");
        let taxa = (*formato).nSamplesPerSec as f64;
        CoTaskMemFree(Some(formato.cast()));
        let em_ms = p.map(|q| q as f64 * 1e3 / taxa);
        println!("período do motor a {taxa} Hz: padrão {:.2} ms, passo {:.2}, menor {:.2}, maior {:.2}", em_ms[0], em_ms[1], em_ms[2], em_ms[3]);
        println!("parado, sem som nenhum: {:.1} Mciclos/s", gasto(|| std::thread::sleep(TOCANDO)));

        println!("XAudio2 (sound.rs)");
        let mut v = Vec::new();
        for _ in 0..ABERTURAS { let t = Instant::now(); let s = crate::sound::Sound::new().expect("XAudio2"); v.push(ms(t.elapsed())); drop(s); }
        resumo("abrir", v);
        let s = crate::sound::Sound::new().unwrap();
        let g = gasto(|| std::thread::sleep(TOCANDO));
        let d = s.desempenho();
        println!("  atraso do motor: {:.2} ms; falhas: {}; {g:.1} Mciclos/s", { d.CurrentLatencyInSamples } as f64 / 48.0, { d.GlitchesSinceEngineStarted });
        drop(s);

        println!("cpal (musica.rs, midia_som.rs)");
        let aparelho = cpal::default_host().default_output_device().expect("alto-falante");
        let config = aparelho.default_output_config().unwrap();
        assert_eq!(config.sample_format(), cpal::SampleFormat::F32);
        let config: cpal::StreamConfig = config.into();
        let mut v = Vec::new();
        // O atraso em regime, em microssegundos: o primeiro pedido vem com a placa vazia e diria zero.
        let (maior, soma) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (mut gastos, voltas, tarde) = (0.0, Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        for vez in 0..ABERTURAS {
            let (tx, rx) = mpsc::channel();
            let (n, atrasadas, pior, total) = (voltas.clone(), tarde.clone(), maior.clone(), soma.clone());
            let (mut primeira, mut ultima) = (true, None::<Instant>);
            let t = Instant::now();
            let fluxo = aparelho.build_output_stream(config.clone(), move |b: &mut [f32], i: &cpal::OutputCallbackInfo| {
                b.fill(0.0);
                if primeira { primeira = false; let _ = tx.send(Instant::now()); }
                let falta = i.timestamp().playback.duration_since(i.timestamp().callback).as_micros() as u64;
                pior.fetch_max(falta, Relaxed); total.fetch_add(falta, Relaxed);
                // Dois períodos sem ser chamado: o que havia na placa acabou.
                if ultima.replace(Instant::now()).is_some_and(|u| u.elapsed() > Duration::from_millis(20)) { atrasadas.fetch_add(1, Relaxed); }
                n.fetch_add(1, Relaxed);
            }, |e| eprintln!("{e}"), None).unwrap();
            fluxo.play().unwrap();
            let quando = rx.recv_timeout(Duration::from_secs(5)).expect("o primeiro pedido de som");
            v.push(ms(quando - t));
            if vez + 1 == ABERTURAS { std::thread::sleep(Duration::from_millis(200)); maior.store(0, Relaxed); soma.store(0, Relaxed); voltas.store(0, Relaxed); tarde.store(0, Relaxed); gastos = gasto(|| std::thread::sleep(TOCANDO)); }
        }
        resumo("de abrir ao primeiro pedido de som", v);
        println!("  atraso até o que é escrito tocar: média {:.2} ms, pior {:.2} ms", soma.load(Relaxed) as f64 / 1e3 / voltas.load(Relaxed) as f64, maior.load(Relaxed) as f64 / 1e3);
        println!("  período {:.2} ms; falhas: {}; {gastos:.1} Mciclos/s", ms(TOCANDO) / voltas.load(Relaxed) as f64, tarde.load(Relaxed));

        for (nome, periodo) in [("IAudioClient3, menor período", None), ("IAudioClient3, período padrão", Some(p[0]))] {
            println!("{nome}");
            // "Entregue" é o mesmo ponto do primeiro pedido do `cpal`; "andou" é a placa tocando de fato.
            let (mut v, mut entregue) = (Vec::new(), Vec::new());
            for _ in 0..ABERTURAS {
                let t = Instant::now();
                let d = abrir(periodo).unwrap();
                entregue.push(ms(t.elapsed()));
                let mut onde = 0;
                while onde == 0 { d.relogio.GetPosition(&mut onde, None).unwrap(); std::hint::spin_loop(); assert!(t.elapsed().as_secs() < 5, "o som não andou"); }
                v.push(ms(t.elapsed()));
            }
            resumo("de abrir ao som entregue", entregue);
            resumo("de abrir ao relógio da placa andar", v);
            let d = abrir(periodo).unwrap();
            let fio = { let mut i = 0; AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut i).unwrap() };
            let (mut voltas, mut falhas, mut cheio) = (0u64, 0u64, Vec::new());
            let g = gasto(|| {
                let t = Instant::now();
                while t.elapsed() < TOCANDO {
                    WaitForSingleObject(d.sinal, 1000);
                    let ha = d.cliente.GetCurrentPadding().unwrap();
                    if ha == 0 && voltas > 0 { falhas += 1; }
                    let n = d.cabem - ha;
                    if n > 0 {
                        let b = d.saida.GetBuffer(n).unwrap();
                        std::slice::from_raw_parts_mut(b.cast::<f32>(), n as usize * d.canais).fill(0.0);
                        d.saida.ReleaseBuffer(n, 0).unwrap();
                    }
                    cheio.push(d.cabem as f64 * 1e3 / d.taxa as f64);
                    voltas += 1;
                }
            });
            let _ = AvRevertMmThreadCharacteristics(fio);
            resumo("atraso do que é escrito", cheio);
            println!("  período {:.2} ms; falhas: {falhas}; {g:.1} Mciclos/s; atraso extra dito pela placa {:.2} ms", ms(TOCANDO) / voltas as f64, d.cliente.GetStreamLatency().unwrap() as f64 / 1e4);
        }
    }
}
