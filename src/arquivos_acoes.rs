//! O QUE MUDA OS ARQUIVOS: copiar, mover, mudar o nome, criar pasta e mandar para a Lixeira. Nada aqui apaga de
//! vez.
//!
//! QUEM FAZ É O WINDOWS (`IFileOperation`, o mesmo do Explorer): a pergunta de "já existe" e a volta pelo Ctrl+Z
//! do Explorer são as dele. O andamento ele conta, e quem mostra é o rodapé da nossa janela.
//!
//! NUNCA COM OS PODERES DAQUI. O Matrix roda como administrador, e mandar para a Lixeira uma pasta do Windows
//! passaria calado. O trabalho vai num processo com os direitos comuns da pessoa (`arquivos_ajudante`), e onde
//! é preciso mais o Windows pergunta. Sem conseguir esse processo, nada é feito.
use crate::arquivos_ajudante::{self as ajudante, Ajudante, Recado};
use crate::recado;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::*;

const CF_HDROP: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fazer {
    Copiar,
    Mover,
    Lixeira,
    Nome,
    Pasta,
}
const TODOS: [Fazer; 5] = [Fazer::Copiar, Fazer::Mover, Fazer::Lixeira, Fazer::Nome, Fazer::Pasta];

#[derive(Clone, Debug, PartialEq)]
pub struct Pedido {
    pub fazer: Fazer,
    pub itens: Vec<PathBuf>,
    /// A pasta que recebe (copiar, mover e criar).
    pub para: PathBuf,
    /// O nome novo (mudar o nome e criar).
    pub nome: OsString,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fim {
    Feito,
    /// A pessoa desistiu, ou pulou algum.
    Parou,
    Falhou,
    /// Não houve como trabalhar sem ser administrador: nada foi feito.
    SemDireitos,
}

impl Pedido {
    fn escrever(&self) -> Recado {
        let fazer = TODOS.iter().position(|f| *f == self.fazer).unwrap_or(0);
        recado!["fazer", fazer.to_string(), self.para.clone(), self.nome.clone()].into_iter().chain(self.itens.iter().map(|i| i.clone().into())).collect()
    }
    fn ler(r: &Recado) -> Option<Pedido> {
        let mut p = r.iter().cloned();
        p.next().filter(|p| p == "fazer")?;
        let fazer = *TODOS.get(p.next()?.to_str()?.parse::<usize>().ok()?)?;
        let (para, nome) = (p.next()?.into(), p.next()?);
        Some(Pedido { fazer, para, nome, itens: p.map(PathBuf::from).collect() })
    }
}

/// Até onde o trabalho foi.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Andamento {
    /// De 0 a 1.
    pub parte: f32,
    /// O arquivo de agora.
    pub nome: String,
}

/// Quem ouve o Windows contar o andamento.
#[implement(IFileOperationProgressSink)]
struct Conta {
    /// `false`: a pessoa mandou parar.
    dizer: Box<dyn Fn(Andamento) -> bool>,
    nome: RefCell<String>,
    disse: Cell<Option<Instant>>,
}
impl Conta {
    fn agora(&self, i: Option<&IShellItem>) -> Result<()> {
        if let Some(n) = i.and_then(|i| unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()) {
            *self.nome.borrow_mut() = unsafe { n.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(n.0 as *const _)) };
        }
        Ok(())
    }
}
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Conta_Impl {
    fn UpdateProgress(&self, tudo: u32, feito: u32) -> Result<()> {
        // Um arquivo pequeno por vez avisa mil vezes por segundo: dez chegam.
        if self.disse.get().is_some_and(|t| t.elapsed() < Duration::from_millis(100)) && feito < tudo {
            return Ok(());
        }
        self.disse.set(Some(Instant::now()));
        let parte = if tudo == 0 { 0. } else { (feito as f32 / tudo as f32).min(1.) };
        if (self.dizer)(Andamento { parte, nome: self.nome.borrow().clone() }) { Ok(()) } else { Err(Error::from(HRESULT(DESISTIU[0] as i32))) }
    }
    fn PreRenameItem(&self, _: u32, i: Option<&IShellItem>, _: &PCWSTR) -> Result<()> { self.agora(i) }
    fn PreMoveItem(&self, _: u32, i: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR) -> Result<()> { self.agora(i) }
    fn PreCopyItem(&self, _: u32, i: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR) -> Result<()> { self.agora(i) }
    fn PreDeleteItem(&self, _: u32, i: Option<&IShellItem>) -> Result<()> { self.agora(i) }
    fn PreNewItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR, _: HRESULT, _: Option<&IShellItem>) -> Result<()> { Ok(()) }
    fn PostMoveItem(&self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR, _: HRESULT, _: Option<&IShellItem>) -> Result<()> { Ok(()) }
    fn PostCopyItem(&self, _: u32, _: Option<&IShellItem>, _: Option<&IShellItem>, _: &PCWSTR, _: HRESULT, _: Option<&IShellItem>) -> Result<()> { Ok(()) }
    fn PostDeleteItem(&self, _: u32, _: Option<&IShellItem>, _: HRESULT, _: Option<&IShellItem>) -> Result<()> { Ok(()) }
    fn PostNewItem(&self, _: u32, _: Option<&IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Option<&IShellItem>) -> Result<()> { Ok(()) }
    fn StartOperations(&self) -> Result<()> { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> { Ok(()) }
    fn ResetTimer(&self) -> Result<()> { Ok(()) }
    fn PauseTimer(&self) -> Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> Result<()> { Ok(()) }
}

/// O nome serve? Devolve ele limpo (o Windows não guarda espaço nem ponto no fim), ou o que dizer.
pub fn nome_serve(s: &str) -> std::result::Result<String, &'static str> {
    let s = s.trim().trim_end_matches(['.', ' ']);
    if s.is_empty() {
        return Err("Escreva um nome");
    }
    if s.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return Err(r#"O nome não pode ter < > : " / \ | ? *"#);
    }
    let antes = s.split('.').next().unwrap_or(s).trim_end().to_ascii_uppercase();
    let porta = |p: &str| antes.strip_prefix(p).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'));
    if matches!(antes.as_str(), "CON" | "PRN" | "AUX" | "NUL") || porta("COM") || porta("LPT") {
        return Err("O Windows guarda esse nome para ele");
    }
    if s.encode_utf16().count() > 255 {
        return Err("O nome passou de 255 letras");
    }
    Ok(s.into())
}

const DESISTIU: [u32; 2] = [0x8027_0000, 0x8007_04C7];

/// Faz, nesta thread. As perguntas que aparecerem são do Windows; com quem ouça o andamento, a janela dele de
/// andamento não aparece.
unsafe fn executar(p: &Pedido, contar: Option<Box<dyn Fn(Andamento) -> bool>>) -> Result<Fim> {
    let item = |c: &Path| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(c.as_os_str()), None);
    let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    let mesma = p.itens.iter().all(|i| i.parent() == Some(p.para.as_path()));
    if p.fazer == Fazer::Mover && mesma {
        return Ok(Fim::Feito);
    }
    let mut jeito = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD;
    if p.fazer == Fazer::Lixeira {
        // O que não cabe na Lixeira some de vez: isso o Windows pergunta antes.
        jeito |= FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING;
    }
    if p.fazer == Fazer::Pasta || p.fazer == Fazer::Copiar && mesma {
        jeito |= FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS;
    }
    if let Some(dizer) = contar {
        // Calado, ele ainda pergunta do que já existe e ainda pede o administrador.
        jeito |= FOF_SILENT | FOFX_SHOWELEVATIONPROMPT;
        let c: IFileOperationProgressSink = Conta { dizer, nome: RefCell::default(), disse: Cell::new(None) }.into();
        op.Advise(&c)?;
    }
    op.SetOperationFlags(jeito)?;
    let nome = HSTRING::from(p.nome.as_os_str());
    match p.fazer {
        Fazer::Pasta => op.NewItem(&item(&p.para)?, 0x10, &nome, PCWSTR::null(), None)?,
        Fazer::Nome => op.RenameItem(&item(p.itens.first().ok_or(Error::from(E_INVALIDARG))?)?, &nome, None)?,
        f => {
            let para = if f == Fazer::Lixeira { None } else { Some(item(&p.para)?) };
            for i in &p.itens {
                let i = item(i)?;
                match f {
                    Fazer::Copiar => op.CopyItem(&i, para.as_ref(), PCWSTR::null(), None)?,
                    Fazer::Mover => op.MoveItem(&i, para.as_ref(), PCWSTR::null(), None)?,
                    _ => op.DeleteItem(&i, None)?,
                }
            }
        }
    }
    match op.PerformOperations() {
        Err(e) if DESISTIU.contains(&(e.code().0 as u32)) => Ok(Fim::Parou),
        Err(e) => Err(e),
        Ok(()) => Ok(if op.GetAnyOperationsAborted()?.as_bool() { Fim::Parou } else { Fim::Feito }),
    }
}

fn dizer_o_erro(p: &Pedido, r: Result<Fim>) -> Fim {
    r.unwrap_or_else(|e| {
        eprintln!("arquivos: {:?} não deu: {e}", p.fazer);
        Fim::Falhou
    })
}

/// Nos testes: aqui mesmo, sem outro processo.
fn fazer_aqui(p: &Pedido) -> Fim {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = dizer_o_erro(p, executar(p, None));
        if com {
            CoUninitialize();
        }
        r
    }
}

const FINS: [Fim; 4] = [Fim::Feito, Fim::Parou, Fim::Falhou, Fim::SemDireitos];

/// O ajudante: recebe um pedido, faz, conta o andamento e sai com a resposta. A janela fechar no meio não o
/// interrompe.
pub unsafe fn servir() -> i32 {
    static PARAR: AtomicBool = AtomicBool::new(false);
    let (manda, chega) = std::sync::mpsc::channel();
    ajudante::ouvir(HWND::default(), move |r| match r {
        Some(r) if r[0] == "parar" => PARAR.store(true, Ordering::Release),
        r => drop(manda.send(r.and_then(Pedido::ler))),
    });
    let Some(p) = chega.recv().ok().flatten() else { return 2 };
    ajudante::vigiar_janelas();
    let contar = |a: Andamento| {
        ajudante::dizer(recado!["andou", ((a.parte * 1000.) as i32).to_string(), a.nome]);
        !PARAR.load(Ordering::Acquire)
    };
    let fim = dizer_o_erro(&p, executar(&p, Some(Box::new(contar))));
    FINS.iter().position(|f| *f == fim).unwrap_or(2) as i32
}

/// Um trabalho em andamento.
#[derive(Default)]
pub struct Obra {
    ajudante: Mutex<Option<Arc<Ajudante>>>,
    parar: AtomicBool,
}
impl Obra {
    /// Para onde está: o que já foi feito fica.
    pub fn parar(&self) {
        self.parar.store(true, Ordering::Release);
        if let Some(a) = &*self.ajudante.lock().unwrap_or_else(|e| e.into_inner()) {
            a.dizer(recado!["parar"]);
        }
    }
}

/// O que se conta enquanto se faz.
pub enum Nota {
    Andou(Andamento),
    /// Uma pergunta do Windows apareceu, ou sumiu.
    Pergunta(bool),
}

/// Pede a `exe`, noutro processo e sem administrador, e espera.
fn mandar(exe: Option<PathBuf>, p: &Pedido, obra: &Obra, notar: impl Fn(Nota) + Send + 'static) -> Fim {
    let ouvir = move |r: Option<Recado>| match r {
        Some(r) if r[0] == "andou" => notar(Nota::Andou(Andamento { parte: ajudante::numero(&r, 1) as f32 / 1000., nome: ajudante::dito(&r, 2) })),
        Some(r) if r[0] == "janela" => notar(Nota::Pergunta(ajudante::dito(&r, 1) != "0")),
        _ => {}
    };
    let Some(a) = exe.and_then(|e| Ajudante::de(&e, "fazer", ouvir)) else { return Fim::SemDireitos };
    // O Matrix pode fechar, e o que começou vai até o fim.
    a.soltar();
    ajudante::deixar_na_frente();
    a.dizer(p.escrever());
    *obra.ajudante.lock().unwrap_or_else(|e| e.into_inner()) = Some(a.clone());
    if obra.parar.load(Ordering::Acquire) {
        a.dizer(recado!["parar"]);
    }
    a.esperar().and_then(|c| FINS.get(c as usize).copied()).unwrap_or(Fim::Falhou)
}

/// Faz numa thread, conta o andamento, e depois avisa.
pub fn fazer(p: Pedido, notar: impl Fn(Nota) + Send + 'static, depois: impl FnOnce(Fim) + Send + 'static) -> Arc<Obra> {
    let obra = Arc::new(Obra::default());
    let o = obra.clone();
    let _ = std::thread::Builder::new().name("matrix-arquivos-fazer".into()).spawn(move || {
        let exe = ajudante::quem();
        depois(if cfg!(test) && exe.is_none() { fazer_aqui(&p) } else { mandar(exe, &p, &o, notar) });
    });
    obra
}

/* ---------------- a área de transferência, a mesma do Explorer ---------------- */

struct AreaAberta;
impl AreaAberta {
    fn nova(h: HWND) -> Option<AreaAberta> {
        // Outro programa pode estar com ela por um instante.
        (0..5).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            unsafe { OpenClipboard(h) }.is_ok()
        }).then_some(AreaAberta)
    }
}
impl Drop for AreaAberta {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn efeito() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

unsafe fn por(formato: u32, b: &[u8]) -> Result<()> {
    let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
    let p = GlobalLock(g) as *mut u8;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(g);
        if SetClipboardData(formato, HANDLE(g.0)).is_ok() {
            return Ok(());
        }
    }
    let _ = GlobalFree(g);
    Err(Error::from(E_FAIL))
}

/// Põe estes na área de transferência, para colar aqui ou no Explorer.
pub fn por_na_area(h: HWND, itens: &[PathBuf], mover: bool) -> bool {
    let cab = DROPFILES { pFiles: std::mem::size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut b = unsafe { std::slice::from_raw_parts(&cab as *const _ as *const u8, std::mem::size_of::<DROPFILES>()) }.to_vec();
    b.extend(itens.iter().flat_map(|i| i.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>()).chain([0]).flat_map(u16::to_le_bytes));
    let Some(_a) = AreaAberta::nova(h) else { return false };
    unsafe { EmptyClipboard().is_ok() && por(CF_HDROP, &b).is_ok() && por(efeito(), &(if mover { 2u32 } else { 5 }).to_le_bytes()).is_ok() }
}

/// Uma imagem na área de transferência (ver `recorte_imagem`): num formato próprio, já pronta, e no bitmap
/// comum, que `montar` escreve direto na memória que o Windows guarda.
pub fn por_imagem(h: HWND, formato: u32, pronta: &[u8], tamanho: usize, montar: impl FnOnce(&mut [u8])) -> Result<()> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, tamanho)?;
        let p = GlobalLock(g) as *mut u8;
        if !p.is_null() {
            montar(std::slice::from_raw_parts_mut(p, tamanho));
            let _ = GlobalUnlock(g);
            if let Some(_a) = AreaAberta::nova(h) {
                if EmptyClipboard().is_ok() && por(formato, pronta).is_ok() && SetClipboardData(windows::Win32::System::Ole::CF_DIB.0 as u32, HANDLE(g.0)).is_ok() {
                    return Ok(());
                }
            }
        }
        let _ = GlobalFree(g);
    }
    Err(Error::from(E_FAIL))
}

pub fn ha_na_area() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP) }.is_ok()
}

/// Os caminhos de uma lista de arquivos do Windows.
pub unsafe fn do_hdrop(d: HDROP) -> Vec<PathBuf> {
    (0..DragQueryFileW(d, u32::MAX, None)).map(|i| {
        let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
        let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
        OsString::from_wide(&b[..n]).into()
    }).collect()
}

/// O que há para colar, e se é para mover.
pub fn da_area(h: HWND) -> Option<(Vec<PathBuf>, bool)> {
    let _a = AreaAberta::nova(h)?;
    unsafe {
        let v = do_hdrop(HDROP(GetClipboardData(CF_HDROP).ok()?.0));
        let mover = GetClipboardData(efeito()).ok().is_some_and(|g| {
            let g = HGLOBAL(g.0);
            let p = GlobalLock(g) as *const u32;
            // Só mover, e não "copiar ou mover".
            let m = !p.is_null() && GlobalSize(g) >= 4 && p.read_unaligned() & 3 == 2;
            let _ = GlobalUnlock(g);
            m
        });
        (!v.is_empty()).then_some((v, mover))
    }
}

pub fn numero_da_area() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}
/// O que foi movido não se cola de novo. Se outro já pôs outra coisa ali, fica.
pub fn esvaziar_a_area(h: HWND, numero: u32) {
    if numero_da_area() == numero {
        if let Some(_a) = AreaAberta::nova(h) {
            let _ = unsafe { EmptyClipboard() };
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    struct Pasta(PathBuf);
    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn pasta(n: &str) -> Pasta {
        let p = std::env::temp_dir().join(format!("matrix-acoes-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        for d in ["de", "para"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        Pasta(p)
    }
    fn faz(fazer: Fazer, itens: &[PathBuf], para: &Path, nome: &str) -> Fim {
        let p = Pedido { fazer, itens: itens.to_vec(), para: para.into(), nome: nome.into() };
        std::thread::spawn(move || fazer_aqui(&p)).join().unwrap()
    }

    #[test]
    fn o_pedido_volta_igual() {
        // Um nome que o Windows aceita e que não é texto válido.
        let torto = OsString::from_wide(&[b'a' as u16, 0xD800, b'b' as u16]);
        for fazer in TODOS {
            let p = Pedido { fazer, itens: vec![r"C:\a b\ç.txt".into(), PathBuf::from(r"D:\").join(&torto)], para: r"\\pc\x".into(), nome: torto.clone() };
            assert_eq!(Pedido::ler(&p.escrever()), Some(p));
        }
        let vazio = Pedido { fazer: Fazer::Pasta, itens: vec![], para: r"C:\".into(), nome: "x".into() };
        assert_eq!(Pedido::ler(&vazio.escrever()), Some(vazio));
        assert!([recado![""], recado!["fazer", "9", "", ""], recado!["fazer", "0"], recado!["parar"]].iter().all(|r| Pedido::ler(r).is_none()));
    }

    #[test]
    fn os_nomes_que_servem() {
        assert_eq!(nome_serve(" Fotos de 2026. "), Ok("Fotos de 2026".into()));
        assert_eq!(nome_serve("console.log"), Ok("console.log".into()));
        for n in ["", " . ", "a/b", "a:b", "con", "NUL.txt", "com1", "a\nb", &"x".repeat(256)] {
            assert!(nome_serve(n).is_err(), "{n:?}");
        }
    }

    #[test]
    fn copia_move_muda_o_nome_e_cria() {
        let p = pasta("tudo");
        let (de, para) = (p.0.join("de"), p.0.join("para"));
        std::fs::write(de.join("um ç.txt"), "um").unwrap();
        std::fs::create_dir(de.join("dentro")).unwrap();
        std::fs::write(de.join(r"dentro\dois.txt"), "dois").unwrap();
        assert_eq!(faz(Fazer::Copiar, &[de.join("um ç.txt"), de.join("dentro")], &para, ""), Fim::Feito);
        assert!(std::fs::read_to_string(para.join("um ç.txt")).unwrap() == "um" && std::fs::read_to_string(para.join(r"dentro\dois.txt")).unwrap() == "dois");
        assert!(de.join("um ç.txt").exists());
        // Copiar para a mesma pasta faz outro, sem perguntar e sem tocar no primeiro.
        assert_eq!(faz(Fazer::Copiar, &[de.join("um ç.txt")], &de, ""), Fim::Feito);
        assert_eq!(std::fs::read_dir(&de).unwrap().count(), 3);
        assert_eq!(faz(Fazer::Nome, &[para.join("um ç.txt")], Path::new(""), "outro.txt"), Fim::Feito);
        assert!(para.join("outro.txt").exists() && !para.join("um ç.txt").exists());
        assert_eq!(faz(Fazer::Mover, &[para.join("outro.txt")], &de, ""), Fim::Feito);
        assert!(de.join("outro.txt").exists() && !para.join("outro.txt").exists());
        assert_eq!(faz(Fazer::Mover, &[de.join("outro.txt")], &de, ""), Fim::Feito, "já está lá");
        assert!(de.join("outro.txt").exists());
        assert_eq!(faz(Fazer::Pasta, &[], &de, "Nova"), Fim::Feito);
        assert_eq!(faz(Fazer::Pasta, &[], &de, "Nova"), Fim::Feito);
        assert!(de.join("Nova").is_dir() && de.join("Nova (2)").is_dir());
        assert_eq!(faz(Fazer::Copiar, &[de.join("não há")], &para, ""), Fim::Falhou);
    }

    /// Vai para a Lixeira de verdade, e dela se tira só este.
    #[test]
    fn a_lixeira_guarda() {
        let p = pasta("lixeira");
        let a = p.0.join(r"de\vai para a lixeira.txt");
        std::fs::write(&a, "guardado").unwrap();
        assert_eq!(faz(Fazer::Lixeira, &[a.clone()], Path::new(""), ""), Fim::Feito);
        assert!(!a.exists());
        // Cada um na Lixeira é um par: `$I` diz de onde veio, `$R` é o arquivo.
        let raiz = PathBuf::from(format!(r"{}\$Recycle.Bin", a.to_str().unwrap()[..2].to_string()));
        let de: Vec<u8> = a.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
        let achado = std::fs::read_dir(raiz).unwrap().flatten().filter_map(|d| std::fs::read_dir(d.path()).ok()).flatten().flatten().map(|e| e.path())
            .find(|e| e.file_name().unwrap().to_string_lossy().starts_with("$I") && std::fs::read(e).is_ok_and(|b| b.windows(de.len()).any(|w| w == de)))
            .expect("está na Lixeira");
        let par = achado.with_file_name(achado.file_name().unwrap().to_string_lossy().replacen("$I", "$R", 1));
        assert_eq!(std::fs::read_to_string(&par).unwrap(), "guardado");
        std::fs::remove_file(par).unwrap();
        std::fs::remove_file(achado).unwrap();
    }

    /// O processo de verdade, com o Matrix de MATRIX_EXE. Aqui se é administrador, e ele não é: numa pasta que
    /// só o administrador muda ele não consegue escrever calado.
    #[test]
    #[ignore = "MATRIX_EXE=<vitrine.exe>, como administrador, na área de trabalho da pessoa"]
    fn o_ajudante_nao_e_administrador() {
        let exe = PathBuf::from(std::env::var_os("MATRIX_EXE").unwrap());
        assert!(crate::elevacao::elevado());
        let p = pasta("ajudante");
        let (de, para) = (p.0.join("de"), p.0.join("para"));
        std::fs::write(de.join("um ç.txt"), "um").unwrap();
        let mandar = |p: Pedido| super::mandar(Some(exe.clone()), &p, &Obra::default(), |_| ());
        let mut t = Vec::new();
        for n in 0..10 {
            let i = Instant::now();
            let nome = format!("Pasta {n}");
            assert_eq!(mandar(Pedido { fazer: Fazer::Pasta, itens: vec![], para: para.clone(), nome: nome.clone().into() }), Fim::Feito);
            t.push(i.elapsed().as_secs_f64() * 1e3);
            assert!(para.join(nome).is_dir());
        }
        t.sort_by(f64::total_cmp);
        println!("criar uma pasta pelo ajudante: mediana {:.0} ms, pior {:.0}", t[5], t[9]);
        assert_eq!(mandar(Pedido { fazer: Fazer::Copiar, itens: vec![de.join("um ç.txt")], para: para.clone(), nome: "".into() }), Fim::Feito);
        assert_eq!(std::fs::read_to_string(para.join("um ç.txt")).unwrap(), "um");

        // O andamento chega, só cresce, e parar no meio para mesmo.
        let grande = de.join("grande.bin");
        std::fs::write(&grande, vec![7u8; 600 << 20]).unwrap();
        let copiar = Pedido { fazer: Fazer::Copiar, itens: vec![grande.clone()], para: para.clone(), nome: "".into() };
        let v = Arc::new(Mutex::new(Vec::new()));
        let i = Instant::now();
        let r = super::mandar(Some(exe.clone()), &copiar, &Obra::default(), {
            let v = v.clone();
            move |n| if let Nota::Andou(a) = n { v.lock().unwrap().push((i.elapsed().as_millis(), a)) }
        });
        let andou = v.lock().unwrap().clone();
        println!("600 MB em {:.0} ms, {} avisos: {:?}", i.elapsed().as_secs_f64() * 1e3, andou.len(), andou.iter().map(|a| (a.0, a.1.parte)).collect::<Vec<_>>());
        assert_eq!(r, Fim::Feito);
        assert!(andou.windows(2).all(|w| w[0].1.parte <= w[1].1.parte) && andou.last().unwrap().1.nome == "grande.bin");
        std::fs::remove_file(para.join("grande.bin")).unwrap();
        let obra = Arc::new(Obra::default());
        let o = obra.clone();
        let r = super::mandar(Some(exe.clone()), &copiar, &obra, move |n| if matches!(n, Nota::Andou(_)) { o.parar() });
        assert_eq!(r, Fim::Parou);
        assert!(grande.exists() && !para.join("grande.bin").exists());

        // O próprio ajudante, chamado como administrador, se recusa.
        assert_eq!(std::process::Command::new(&exe).args([ajudante::ARG, "fazer"]).stdin(std::process::Stdio::null()).status().unwrap().code(), Some(3));
    }

    /// Mexe na área de transferência: só na estação separada do ssh.
    #[test]
    #[ignore = "troca o que está na área de transferência"]
    fn a_area_de_transferencia_vai_e_volta() {
        let v = vec![PathBuf::from(r"C:\um ç.txt"), PathBuf::from(r"D:\dois três")];
        for mover in [true, false] {
            assert!(por_na_area(HWND::default(), &v, mover) && ha_na_area());
            assert_eq!(da_area(HWND::default()), Some((v.clone(), mover)));
        }
        esvaziar_a_area(HWND::default(), numero_da_area() - 1);
        assert!(ha_na_area(), "outro já mexeu: fica");
        esvaziar_a_area(HWND::default(), numero_da_area());
        assert!(!ha_na_area() && da_area(HWND::default()).is_none());
    }
}
