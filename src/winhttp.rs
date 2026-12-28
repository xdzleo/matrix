//! Uma leitura simples pela rede do próprio Windows (WinHTTP), sem abrir o `curl.exe`.
//!
//! O EXOPHASE fica atrás da Cloudflare, que recusa o cliente HTTP do Matrix e aceita o do Windows,
//! desde que ele fale HTTP/2 (medido em 28/12/2026: sem HTTP/2 ela responde 403). A sessão fica
//! aberta: a segunda leitura aproveita a conexão da primeira.
use core::ffi::c_void;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const PRAZO: Duration = Duration::from_secs(15);

struct H(*mut c_void);
unsafe impl Send for H {}
unsafe impl Sync for H {}
impl Drop for H { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }
fn h(p: *mut c_void) -> Option<H> { (!p.is_null()).then_some(H(p)) }

/// "https://casa/caminho?x" em (casa, "/caminho?x"). Só https.
fn partir(url: &str) -> Option<(&str, &str)> {
    let r = url.strip_prefix("https://")?;
    let i = r.find('/').unwrap_or(r.len());
    Some((&r[..i], if i == r.len() { "/" } else { &r[i..] })).filter(|(c, _)| !c.is_empty() && !c.contains(':'))
}

/// O código da resposta e o corpo. `None`: não houve resposta inteira no prazo.
pub fn pegar(url: &str, agente: &str) -> Option<(u32, Vec<u8>)> {
    static SESSAO: OnceLock<Option<H>> = OnceLock::new();
    let (casa, caminho) = partir(url)?;
    let ate = Instant::now() + PRAZO;
    unsafe {
        let s = SESSAO.get_or_init(|| {
            let s = h(WinHttpOpen(&HSTRING::from(agente), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
            let _ = WinHttpSetOption(Some(s.0), WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, Some(&WINHTTP_PROTOCOL_FLAG_HTTP2.to_le_bytes()));
            let _ = WinHttpSetTimeouts(s.0, 5000, 5000, 8000, 8000);
            Some(s)
        }).as_ref()?;
        let c = h(WinHttpConnect(s.0, &HSTRING::from(casa), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let r = h(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(caminho), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let aceita: Vec<u16> = "Accept: */*\r\n".encode_utf16().collect();
        WinHttpSendRequest(r.0, Some(&aceita), None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut codigo, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut codigo as *mut u32).cast()), &mut n, std::ptr::null_mut()).ok()?;
        let mut corpo = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut lido = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut lido).ok()?;
            if lido == 0 { return Some((codigo, corpo)); }
            corpo.extend_from_slice(&buf[..lido as usize]);
            if Instant::now() >= ate || corpo.len() > 32 << 20 { return None; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parte_o_endereco() {
        assert_eq!(partir("https://a.com/b?c=d"), Some(("a.com", "/b?c=d")));
        assert_eq!(partir("https://a.com"), Some(("a.com", "/")));
        assert_eq!((partir("http://a.com/"), partir("https:///x")), (None, None));
    }
}
