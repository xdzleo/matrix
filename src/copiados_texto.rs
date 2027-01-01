//! O TEXTO DENTRO DAS IMAGENS COPIADAS, lido pelo próprio Windows (`Windows.Media.Ocr`). Nada sai deste PC.
//!
//! SÓ AO ABRIR A LISTA (Win+V), e cada imagem uma vez: quem tira fotos da tela no meio de um jogo não paga por uma
//! leitura que talvez nunca use. Numa thread de prioridade baixa, da mais nova para a mais velha.
//!
//! A ideia de achar uma imagem copiada pelo texto dela é a do DeskBox (GPL-3.0, Tianyu Zhu).
use super::*;
use std::sync::atomic::AtomicBool;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};

static LENDO: AtomicBool = AtomicBool::new(false);

/// Lê as que faltam. Volta na hora.
pub fn ler_as_imagens() {
    if com(|v| v.iter().all(|c| !falta(c))) || LENDO.swap(true, Ordering::AcqRel) {
        return;
    }
    let ler = || {
        if let Some(l) = leitor() {
            // Uma que chegou enquanto se lia também entra.
            while let Some(c) = com(|v| v.iter().find(|c| falta(c)).cloned()) {
                let b = c.partes.first().and_then(|p| unsafe { descomprimir(p) });
                let t = b.and_then(|b| self::ler(&l, &b)).unwrap_or_default();
                let ha = !t.is_empty();
                let _ = c.lido.set(t);
                if ha {
                    crate::copiados_vidro::chegou();
                }
            }
        }
        LENDO.store(false, Ordering::Release);
    };
    if std::thread::Builder::new().name("matrix-copiados-texto".into()).spawn(ler).is_err() {
        LENDO.store(false, Ordering::Release);
    }
}

fn falta(c: &Copiado) -> bool {
    c.mostra.mini.is_some() && c.lido.get().is_none()
}

/// O leitor nos idiomas da pessoa. `None`: este Windows não tem nenhum instalado.
pub(super) fn leitor() -> Option<OcrEngine> {
    unsafe {
        // Esperar pela resposta pede uma thread sem janela.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
    OcrEngine::TryCreateFromUserProfileLanguages().ok()
}

/// As linhas de texto de um DIB.
pub(super) fn ler(l: &OcrEngine, dib: &[u8]) -> Option<String> {
    let maior = OcrEngine::MaxImageDimension().ok()?.min(8192) as i32;
    let (w, h, px) = unsafe { encolher(dib, (maior, maior)) }?;
    let ler = || -> Result<String> {
        let d = DataWriter::new()?;
        d.WriteBytes(&px)?;
        let foto = SoftwareBitmap::CreateCopyFromBuffer(&d.DetachBuffer()?, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
        let r = l.RecognizeAsync(&foto)?.get()?;
        let mut linhas = Vec::new();
        for x in r.Lines()? {
            linhas.push(x.Text()?.to_string());
        }
        Ok(linhas.join("\r\n"))
    };
    ler().ok()
}
