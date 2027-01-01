//! O MENU DO BOTÃO DIREITO num ícone da barra, como o da barra do Windows: outra janela, mandar
//! para a outra tela, minimizar, fechar e encerrar.
//!
//! É o menu do próprio Windows, no escuro, numa thread dele: aberto, ele prende quem o chamou, e
//! no laço do Matrix a tela inteira parava até a pessoa escolher. A escolha vai para a fila de
//! pedidos da barra, e o laço a atende como um clique.
use crate::barra_console::{Acao, Item};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A janela do menu aberto (0 sem menu).
static ABERTO: AtomicUsize = AtomicUsize::new(0);

/// O menu está na frente? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

/// Uma linha do menu: o texto e o que ela pede. Sem texto, o traço.
pub type Linha = (&'static str, Vec<Acao>);

/// O que dá para fazer com este ícone. Vazio: os botões da barra, que não são programas.
pub fn linhas(item: &Item, frente: usize, tela: isize, telas: usize) -> Vec<Linha> {
    if item.botao() {
        return Vec::new();
    }
    let traco = || ("", Vec::new());
    let mut v: Vec<Linha> = Vec::new();
    if let Some(j) = item.jogo.as_ref().filter(|_| item.janelas.is_empty()) {
        return vec![(if j.guardado { "Retomar" } else { "Jogar" }, vec![Acao::Jogar(j.alvo.clone())])];
    }
    if let Some(atalho) = item.atalho.clone() {
        v.push((if item.janelas.is_empty() { "Abrir" } else { "Abrir de novo" }, vec![Acao::Abrir { atalho, exe: item.exe.clone(), tela }]));
    }
    let Some(janela) = crate::barra_console::janela_a_arrumar(item, frente) else { return v };
    if !v.is_empty() { v.push(traco()); }
    if telas > 1 {
        v.push(("Mandar para a outra tela", vec![Acao::OutraTela(janela)]));
    }
    v.push(("Minimizar", vec![Acao::Minimizar(janela)]));
    v.push(traco());
    let todas = |f: fn(usize) -> Acao| item.janelas.iter().map(|(h, _)| f(*h)).collect::<Vec<_>>();
    v.push((if item.janelas.len() > 1 { "Fechar todas as janelas" } else { "Fechar" }, todas(Acao::Fechar)));
    // O nome é conferido de novo na hora, pelo processo: aqui é só para não oferecer à toa.
    let nome = item.exe.rsplit('\\').next().unwrap_or("");
    if nome.is_empty() || crate::alternar::pode_forcar(nome) {
        v.push(("Encerrar tarefa", todas(Acao::Forcar)));
    }
    v
}

/// Abre o menu com o pé neste ponto da tela.
pub fn abrir(linhas: Vec<Linha>, x: i32, y: i32) {
    if linhas.is_empty() || ABERTO.load(Ordering::Acquire) != 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("matrix-menu-barra".into()).spawn(move || unsafe {
        let antes = GetForegroundWindow();
        let Ok(dono) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("STATIC"), w!("Menu da barra"), WS_POPUP, x, y, 0, 0, None, None, None, None) else { return };
        if ABERTO.compare_exchange(0, dono.0 as usize, Ordering::AcqRel, Ordering::Acquire).is_err() {
            let _ = DestroyWindow(dono);
            return;
        }
        let escolha = mostrar(dono, &linhas, x, y);
        // A frente volta a quem a tinha, se ninguém a tomou.
        if GetForegroundWindow() == dono && IsWindow(antes).as_bool() {
            let _ = SetForegroundWindow(antes);
        }
        ABERTO.store(0, Ordering::Release);
        let _ = DestroyWindow(dono);
        if let Some((_, acoes)) = escolha.and_then(|i| linhas.into_iter().nth(i)) {
            crate::barra_console::pedir_do_menu(acoes);
        }
    });
}

unsafe fn mostrar(dono: HWND, linhas: &[Linha], x: i32, y: i32) -> Option<usize> {
    crate::area::janela::menu_escuro();
    let m = CreatePopupMenu().ok()?;
    for (i, (texto, _)) in linhas.iter().enumerate() {
        let _ = match *texto {
            "" => AppendMenuW(m, MF_SEPARATOR, 0, None),
            t => AppendMenuW(m, MF_STRING, i + 1, &HSTRING::from(t)),
        };
    }
    // Sem a frente, o menu não fecha com um clique fora dele.
    crate::foco_trava::liberar();
    let _ = SetForegroundWindow(dono);
    let qual = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0, x, y, dono, None).0 as usize;
    let _ = DestroyMenu(m);
    qual.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn textos(v: &[Linha]) -> Vec<&'static str> {
        v.iter().map(|l| l.0).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn o_menu_fecha_e_encerra_como_o_do_windows() {
        let app = Item { exe: r"c:\a\bloco.exe".into(), janelas: vec![(5, "um".into()), (6, "dois".into())], recente: 6, ..Default::default() };
        let v = linhas(&app, 0, 7, 2);
        assert_eq!(textos(&v), ["Mandar para a outra tela", "Minimizar", "Fechar todas as janelas", "Encerrar tarefa"]);
        assert_eq!(v.last().unwrap().1, [Acao::Forcar(5), Acao::Forcar(6)]);
        assert_eq!(v[0].1, [Acao::OutraTela(6)], "a usada por último");
        assert_eq!(linhas(&app, 5, 7, 2)[0].1, [Acao::OutraTela(5)], "ou a da frente");
        let uma = Item { janelas: vec![(5, "um".into())], ..app.clone() };
        assert_eq!(textos(&linhas(&uma, 0, 7, 1)), ["Minimizar", "Fechar", "Encerrar tarefa"], "com uma tela não há para onde mandar");
    }

    #[test]
    fn o_fixado_abre_e_os_botoes_nao_tem_menu() {
        let fixado = Item { exe: r"c:\a\bloco.exe".into(), atalho: Some(PathBuf::from("bloco.lnk")), ..Default::default() };
        assert_eq!(textos(&linhas(&fixado, 0, 7, 2)), ["Abrir"]);
        let aberto = Item { janelas: vec![(5, "um".into())], ..fixado };
        assert_eq!(textos(&linhas(&aberto, 0, 7, 2)), ["Abrir de novo", "Mandar para a outra tela", "Minimizar", "Fechar", "Encerrar tarefa"]);
        assert!(linhas(&Item::botao_iniciar(), 0, 7, 2).is_empty());
    }

    #[test]
    fn o_explorer_nao_se_encerra_pelo_menu() {
        let pasta = Item { exe: r"C:\Windows\explorer.exe".into(), janelas: vec![(5, "Documentos".into())], ..Default::default() };
        assert_eq!(textos(&linhas(&pasta, 0, 7, 1)), ["Minimizar", "Fechar"]);
    }
}
