//! A CAIXA DE ERRO DO WINDOWS NA ABERTURA DE UM JOGO ("eldenring.exe - Application Error").
//!
//! Ela não é do jogo nem de programa nenhum: quem a desenha é o próprio sistema (csrss), por cima de tudo,
//! e o processo do jogo fica parado esperando o OK. O Matrix seguia em "Abrindo" atrás dela. Aqui ela é
//! achada pelo nome do executável, lida e fechada, e o motivo vai para a tela do jogo.
//!
//! O caso mais comum tem conserto na hora: um ReShade na pasta de um jogo com anti-cheat, que o recusa. A
//! pessoa decide; o arquivo é guardado com outro nome, nunca apagado.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Erro { pub janela: isize, pub exe: String, pub texto: String }

/// "eldenring.exe - Application Error" é do `eldenring.exe`, em qualquer idioma.
fn exe_do_titulo(titulo: &str) -> Option<&str> {
    let (exe, _) = titulo.split_once(" - ")?;
    (exe.len() > 4 && exe.is_char_boundary(exe.len() - 4) && exe[exe.len() - 4..].eq_ignore_ascii_case(".exe")).then_some(exe)
}
/// As caixas de erro que estão na tela agora.
pub fn abertas() -> Vec<Erro> {
    unsafe extern "system" fn ver(h: HWND, l: LPARAM) -> BOOL {
        let mut c = [0u16; 16];
        let n = GetClassNameW(h, &mut c).max(0) as usize;
        if n != 6 || String::from_utf16_lossy(&c[..n]) != "#32770" || !IsWindowVisible(h).as_bool() { return BOOL(1); }
        let mut t = [0u16; 300];
        let n = GetWindowTextW(h, &mut t).max(0) as usize;
        let titulo = String::from_utf16_lossy(&t[..n]);
        if let Some(exe) = exe_do_titulo(&titulo) {
            // Só a do sistema: um programa qualquer pode ter um título parecido.
            let dono = crate::aviso::exe_de(crate::bridge_win::dono(h));
            if dono.is_empty() || dono == "csrss.exe" {
                (*(l.0 as *mut Vec<Erro>)).push(Erro { janela: h.0 as isize, exe: exe.into(), texto: crate::bridge_win::texto_do_aviso(h).unwrap_or_default() });
            }
        }
        BOOL(1)
    }
    let mut v = Vec::new();
    unsafe { crate::bridge_win::cada_janela(ver, LPARAM(&mut v as *mut _ as isize)); }
    v
}
impl Erro {
    pub fn fechar(&self) { unsafe { let _ = PostMessageW(HWND(self.janela as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
    fn codigo(&self) -> Option<String> {
        let i = self.texto.to_ascii_lowercase().find("0x")?;
        let c: String = self.texto[i + 2..].chars().take_while(char::is_ascii_hexdigit).collect();
        (c.len() >= 4).then(|| c.trim_start_matches('0').to_ascii_uppercase())
    }
    fn dll(&self) -> Option<&str> {
        self.texto.split(|c: char| c.is_whitespace() || matches!(c, '"' | '“' | '”' | '\'' | ',' | '\\')).map(|p| p.trim_end_matches('.'))
            .find(|p| p.len() > 4 && p.to_ascii_lowercase().ends_with(".dll"))
    }
    /// O que a tela do jogo diz.
    pub fn motivo(&self, jogo: &str) -> String {
        let jogo = if jogo.is_empty() { "O jogo" } else { jogo };
        match (self.dll(), self.codigo().as_deref()) {
            (Some(d), _) => format!("{jogo} não abriu: o Windows não achou o arquivo {d}, ou ele não serve para este jogo. Verifique os arquivos do jogo."),
            (_, Some(c @ "C000007B")) => format!("{jogo} não abriu: o Windows recusou um dos arquivos dele (código 0x{c}). Verifique os arquivos do jogo."),
            (_, Some(c)) => format!("{jogo} não abriu: o Windows não conseguiu iniciar o {} (código 0x{c}). Verifique os arquivos do jogo.", self.exe),
            _ if self.texto.is_empty() => format!("{jogo} não abriu: o Windows mostrou um erro ao iniciar o {}.", self.exe),
            _ => format!("{jogo} não abriu. O Windows avisou: “{}”", self.texto),
        }
    }
}

/// O executável com este nome dentro da pasta do jogo.
pub fn no_jogo(raiz: &Path, exe: &str) -> Option<PathBuf> {
    let mut fila = std::collections::VecDeque::from([(raiz.to_path_buf(), 0u32)]);
    let mut vistas = 0;
    while let Some((d, fundo)) = fila.pop_front() {
        vistas += 1;
        if vistas > 3000 { return None; }
        let aqui = d.join(exe);
        if aqui.is_file() { return Some(aqui); }
        if fundo < 6 {
            fila.extend(std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| (e.path(), fundo + 1)));
        }
    }
    None
}
/// O ReShade que entra junto com este executável.
pub fn reshade(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    crate::renodx::na_pasta(dir).reshade.map(|n| dir.join(n)).filter(|p| p.is_file())
}
fn guardado(mod_: &Path) -> PathBuf {
    let nome = mod_.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (0..).map(|n| mod_.with_file_name(if n == 0 { format!("{nome}.guardado") } else { format!("{nome}.guardado{n}") })).find(|p| !p.exists()).unwrap()
}
/// Tira o mod do caminho sem apagar nada.
pub fn guardar(mod_: &Path) -> Result<PathBuf, String> {
    let para = guardado(mod_);
    std::fs::rename(mod_, &para).map_err(|e| format!("Não deu para guardar o {}: {e}", mod_.display()))?;
    Ok(para)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(exe: &str, texto: &str) -> Erro { Erro { janela: 0, exe: exe.into(), texto: texto.into() } }
    #[test]
    fn o_erro_vira_uma_frase_que_diz_o_motivo() {
        assert_eq!(exe_do_titulo("eldenring.exe - Application Error"), Some("eldenring.exe"));
        assert_eq!(exe_do_titulo("jogo.EXE - Erro de Aplicativo"), Some("jogo.EXE"));
        assert!(exe_do_titulo("Bloco de Notas - x").is_none() && exe_do_titulo("sem traço.exe").is_none());
        // O texto como veio do ELDEN RING em 27/12/2026.
        let m = e("eldenring.exe", "The application was unable to start correctly (0xc000007b). Click OK to close the application.").motivo("ELDEN RING");
        assert!(m.starts_with("ELDEN RING não abriu") && m.contains("0xC000007B"), "{m}");
        let m = e("j.exe", "The code execution cannot proceed because MSVCP140.dll was not found. Reinstalling the program may fix this problem.").motivo("J");
        assert!(m.contains("MSVCP140.dll"), "{m}");
        assert!(e("j.exe", "").motivo("").contains("j.exe"));
    }
    #[test]
    fn o_mod_e_guardado_e_nunca_apagado() {
        let d = std::env::temp_dir().join(format!("matrix-erro-windows-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Game")).unwrap();
        std::fs::write(d.join("Game/j.exe"), b"MZ").unwrap();
        assert_eq!(no_jogo(&d, "j.exe"), Some(d.join("Game").join("j.exe")));
        assert!(no_jogo(&d, "outro.exe").is_none() && reshade(&d.join("Game/j.exe")).is_none());
        let m = d.join("Game/dxgi.dll");
        for (n, nome) in ["dxgi.dll.guardado", "dxgi.dll.guardado1"].iter().enumerate() {
            std::fs::write(&m, [n as u8]).unwrap();
            assert_eq!(guardar(&m).unwrap(), d.join("Game").join(nome));
            assert!(!m.exists() && std::fs::read(d.join("Game").join(nome)).unwrap() == [n as u8]);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
