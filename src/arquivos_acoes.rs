//! O QUE MUDA OS ARQUIVOS: copiar, mover, mudar o nome, criar pasta e mandar para a Lixeira. Nada aqui apaga de
//! vez.
//!
//! QUEM FAZ É O WINDOWS (`IFileOperation`, o mesmo do Explorer): o andamento, a pergunta de "já existe" e a
//! volta pelo Ctrl+Z do Explorer são os dele.
//!
//! NUNCA COM OS PODERES DAQUI. O Matrix roda como administrador, e mandar para a Lixeira uma pasta do Windows
//! passaria calado. O trabalho vai num processo com os direitos comuns da pessoa (`--arquivos-fazer`), e onde
//! é preciso mais o Windows pergunta. Sem conseguir esse processo, nada é feito.
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::*;

pub const ARG: &str = "--arquivos-fazer";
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
    /// Nomes do Windows podem não ser texto válido: vai em UTF-16 cru, com um zero no fim de cada parte.
    fn escrever(&self) -> Vec<u8> {
        let v = OsString::from(TODOS.iter().position(|f| *f == self.fazer).unwrap_or(0).to_string());
        [v.as_os_str(), self.para.as_os_str(), &self.nome].into_iter().chain(self.itens.iter().map(|i| i.as_os_str())).flat_map(|p| p.encode_wide().chain([0]).collect::<Vec<_>>()).flat_map(u16::to_le_bytes).collect()
    }
    fn ler(b: &[u8]) -> Option<Pedido> {
        let v: Vec<u16> = b.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let mut p = v.strip_suffix(&[0])?.split(|c| *c == 0).map(OsString::from_wide);
        let fazer = *TODOS.get(p.next()?.to_str()?.parse::<usize>().ok()?)?;
        let (para, nome) = (p.next()?.into(), p.next()?);
        Some(Pedido { fazer, para, nome, itens: p.map(PathBuf::from).collect() })
    }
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

/// Faz, nesta thread. As janelas que aparecerem são do Windows.
unsafe fn executar(p: &Pedido) -> Result<Fim> {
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
    const DESISTIU: [u32; 2] = [0x8027_0000, 0x8007_04C7];
    match op.PerformOperations() {
        Err(e) if DESISTIU.contains(&(e.code().0 as u32)) => Ok(Fim::Parou),
        Err(e) => Err(e),
        Ok(()) => Ok(if op.GetAnyOperationsAborted()?.as_bool() { Fim::Parou } else { Fim::Feito }),
    }
}

fn fazer_aqui(p: &Pedido) -> Fim {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = executar(p).unwrap_or_else(|e| {
            eprintln!("arquivos: {:?} não deu: {e}", p.fazer);
            Fim::Falhou
        });
        if com {
            CoUninitialize();
        }
        r
    }
}

/// O processo sem administrador: lê o pedido, faz e sai com a resposta.
pub fn processo(recado: &Path) -> i32 {
    // Só um pedido nosso é lido e apagado: o argumento é de quem quiser chamar.
    let nosso = recado.extension() == Some(OsStr::new("pedido-matrix"));
    let p = nosso.then(|| std::fs::read(recado).ok()).flatten().and_then(|b| Pedido::ler(&b));
    if p.is_some() {
        let _ = std::fs::remove_file(recado);
    }
    // Com poderes demais, não.
    if crate::elevacao::elevado() {
        return 3;
    }
    match p.map_or(Fim::Falhou, |p| fazer_aqui(&p)) {
        Fim::Feito => 0,
        Fim::Parou => 1,
        Fim::Falhou => 2,
        Fim::SemDireitos => 3,
    }
}

fn mandar(p: &Pedido) -> Fim {
    if cfg!(test) {
        return fazer_aqui(p);
    }
    std::env::current_exe().map_or(Fim::Falhou, |eu| mandar_a(&eu, p))
}

/// Pede a `eu`, noutro processo e sem administrador, e espera.
fn mandar_a(eu: &Path, p: &Pedido) -> Fim {
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let recado = std::env::temp_dir().join(format!("{}-{}-{}.pedido-matrix", std::process::id(), N.fetch_add(1, Ordering::Relaxed), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    let gravou = std::fs::File::options().write(true).create_new(true).open(&recado).and_then(|mut f| f.write_all(&p.escrever()));
    let codigo = gravou.ok().and_then(|()| {
        let args = [OsString::from(ARG), recado.clone().into()];
        let pasta = eu.parent()?;
        if !crate::elevacao::elevado() {
            return std::process::Command::new(eu).args(&args).current_dir(pasta).status().ok()?.code();
        }
        let h = crate::elevacao::Fecha(crate::elevacao::abrir_comum(eu, &args, pasta)?);
        unsafe {
            use windows::Win32::System::Threading::*;
            WaitForSingleObject(h.0, INFINITE);
            let mut c = 0;
            GetExitCodeProcess(h.0, &mut c).ok()?;
            Some(c as i32)
        }
    });
    let _ = std::fs::remove_file(&recado);
    match codigo {
        Some(0) => Fim::Feito,
        Some(1) => Fim::Parou,
        None | Some(3) => Fim::SemDireitos,
        _ => Fim::Falhou,
    }
}

/// Faz numa thread, e depois avisa.
pub fn fazer(p: Pedido, depois: impl FnOnce(Fim) + Send + 'static) {
    let _ = std::thread::Builder::new().name("matrix-arquivos-fazer".into()).spawn(move || depois(mandar(&p)));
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

/// O que há para colar, e se é para mover.
pub fn da_area(h: HWND) -> Option<(Vec<PathBuf>, bool)> {
    let _a = AreaAberta::nova(h)?;
    unsafe {
        let d = HDROP(GetClipboardData(CF_HDROP).ok()?.0);
        let v: Vec<PathBuf> = (0..DragQueryFileW(d, u32::MAX, None)).map(|i| {
            let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
            let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
            OsString::from_wide(&b[..n]).into()
        }).collect();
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
        assert!([&b""[..], b"9\0\0\0", b"0"].iter().all(|b| Pedido::ler(b).is_none()));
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
        let mut t = Vec::new();
        for n in 0..10 {
            let i = std::time::Instant::now();
            let nome = format!("Pasta {n}");
            assert_eq!(mandar_a(&exe, &Pedido { fazer: Fazer::Pasta, itens: vec![], para: para.clone(), nome: nome.clone().into() }), Fim::Feito);
            t.push(i.elapsed().as_secs_f64() * 1e3);
            assert!(para.join(nome).is_dir());
        }
        t.sort_by(f64::total_cmp);
        println!("criar uma pasta pelo ajudante: mediana {:.0} ms, pior {:.0}", t[5], t[9]);
        assert_eq!(mandar_a(&exe, &Pedido { fazer: Fazer::Copiar, itens: vec![de.join("um ç.txt")], para: para.clone(), nome: "".into() }), Fim::Feito);
        assert_eq!(std::fs::read_to_string(para.join("um ç.txt")).unwrap(), "um");
        // O próprio ajudante, chamado como administrador, se recusa.
        let recado = p.0.join("x.pedido-matrix");
        std::fs::write(&recado, Pedido { fazer: Fazer::Pasta, itens: vec![], para: para.clone(), nome: "não".into() }.escrever()).unwrap();
        assert_eq!(std::process::Command::new(&exe).arg(ARG).arg(&recado).status().unwrap().code(), Some(3));
        assert!(!para.join("não").exists());
        // E um arquivo que não é pedido nosso não é tocado.
        let outro = p.0.join("meu.txt");
        std::fs::write(&outro, "meu").unwrap();
        std::process::Command::new(&exe).arg(ARG).arg(&outro).status().unwrap();
        assert!(outro.exists());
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
