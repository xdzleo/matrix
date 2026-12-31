//! A TROCA DE APLICATIVO: o botão Xbox/PS segurado, como no modo Xbox do Windows.
//!
//! Aqui mora só o que fala com o Windows: quais janelas estão abertas (a mesma regra
//! do Alt+Tab), o ícone de cada programa e a imagem ao vivo de cada janela. A
//! navegação é de `console_model` (`Page::Switcher`), e o desenho de `console_layout`.
//!
//! A IMAGEM AO VIVO É DO PRÓPRIO WINDOWS (miniatura do DWM): ela é composta por cima da
//! janela da Vitrine, no retângulo que a gente pede, sem cópia nenhuma passando por
//! aqui. É a mesma que o Alt+Tab e o modo Xbox mostram. Por isso nada do que a Vitrine
//! desenha pode ficar dentro do retângulo da imagem: ficaria por baixo dela.
use std::sync::mpsc;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Uma janela aberta, como a troca de aplicativo mostra.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Janela {
    pub hwnd: usize,
    pub titulo: String,
    /// A chave do ícone do programa no cache de ícones; vazia quando não deu para ler.
    pub icone: String,
    /// A fatia do ícone na placa, ou -1 enquanto ele não subiu.
    pub slot: i32,
    /// O nome do app para o Windows (AppUserModelID), só na lista da barra.
    pub aumid: String,
    /// O monitor dela.
    pub tela: isize,
}

const LADO: usize = crate::covers::ICON_SIDE as usize;

/// Extrai em segundo plano os ícones que ainda não estão no cache: a primeira leitura de um
/// programa custa disco. Avisa quais não existem.
pub fn pedir_icones(chaves: Vec<String>, tx: mpsc::Sender<Vec<String>>) {
    let _ = std::thread::Builder::new().name("vitrine-janelas".into()).spawn(move || {
        crate::covers::init_com();
        let cache = crate::covers::Cache::icons();
        let faltam = chaves
            .into_iter()
            .filter(|chave| {
                if cache.has(chave) {
                    return false;
                }
                let icone = unsafe { icone_de(&chave["app-icone:".len()..]) }.map(|rgba| crate::bc7::encode(&rgba, LADO, LADO));
                !icone.is_some_and(|blocos| cache.put(chave, &blocos).is_ok())
            })
            .collect();
        let _ = tx.send(faltam);
        crate::wake::notify();
    });
}

/// Põe no cache de ícones os que ainda não estão (chaves "app-icone:<caminho do Shell>").
/// Devolve quantos entraram. Lento na primeira vez de cada programa: fora da tela.
pub fn preparar_icones(chaves: &[String]) -> usize {
    let cache = crate::covers::Cache::icons();
    let mut novos = 0;
    for chave in chaves {
        let Some(caminho) = chave.strip_prefix("app-icone:") else { continue };
        if caminho.is_empty() || cache.has(chave) { continue; }
        if let Some(blocos) = unsafe { icone_de(caminho) }.map(|rgba| crate::bc7::encode(&rgba, LADO, LADO)) {
            if cache.put(chave, &blocos).is_ok() { novos += 1; }
        }
    }
    novos
}

/// As janelas que o Alt+Tab mostraria, da mais recente para a mais antiga. As da
/// própria Vitrine ficam de fora: ela tem o cartão dela, sempre o primeiro.
pub unsafe fn listar(_propria: HWND) -> Vec<Janela> {
    varrer(|_| false).into_iter().map(|j| j.0).collect()
}

/// As janelas da barra: as da troca de aplicativo, menos as que o próprio programa tirou da barra
/// e as que o clique atravessa (enfeite por cima da tela).
pub unsafe fn listar_barra() -> Vec<Janela> {
    listar_as_duas().into_iter().filter(|j| j.1).map(|j| j.0).collect()
}

/// As da troca, cada uma com "é também da barra".
pub unsafe fn listar_as_duas() -> Vec<(Janela, bool)> {
    varrer(|h| !fora_da_barra(h) && !atravessa(h))
}

/// As janelas de cada processo, com o título: as mesmas da troca de aplicativo.
pub unsafe fn janelas_por_processo() -> std::collections::HashMap<u32, Vec<(usize, String)>> {
    let mut v = std::collections::HashMap::<u32, Vec<(usize, String)>>::new();
    for (j, _) in varrer(|_| false) {
        v.entry(dono_de_verdade(HWND(j.hwnd as *mut _))).or_default().push((j.hwnd, j.titulo));
    }
    v
}

/// As do Alt+Tab do teclado, na pilha do Windows. As do Matrix também: no teclado ele é mais um programa.
pub unsafe fn do_teclado() -> Vec<HWND> {
    let mut v = todas();
    v.retain(|h| na_troca(*h, 0));
    v
}

/// O que se mostra de uma delas.
pub unsafe fn detalhes(hwnd: HWND) -> Janela {
    let exe = programa(hwnd, dono_de_verdade(hwnd));
    Janela {
        hwnd: hwnd.0 as usize,
        titulo: titulo_de(hwnd),
        icone: if exe.is_empty() { String::new() } else { format!("app-icone:{exe}") },
        slot: -1,
        aumid: String::new(),
        tela: crate::monitors::of_window(hwnd).0 as isize,
    }
}

unsafe fn todas() -> Vec<HWND> {
    let mut todas: Vec<HWND> = Vec::with_capacity(1024);
    unsafe extern "system" fn junta(hwnd: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(hwnd);
        true.into()
    }
    let _ = EnumWindows(Some(junta), LPARAM(&mut todas as *mut _ as isize));
    todas
}

unsafe fn varrer(na_barra: impl Fn(HWND) -> bool) -> Vec<(Janela, bool)> {
    let nosso = GetCurrentProcessId();
    let mut lista = Vec::new();
    for hwnd in todas() {
        if !na_troca(hwnd, nosso) {
            continue;
        }
        let barra = na_barra(hwnd);
        let pid = dono_de_verdade(hwnd);
        let exe = programa(hwnd, pid);
        lista.push((Janela {
            hwnd: hwnd.0 as usize,
            titulo: titulo_de(hwnd),
            icone: if exe.is_empty() { String::new() } else { format!("app-icone:{exe}") },
            slot: -1,
            aumid: if barra { nome_do_app(hwnd, pid) } else { String::new() },
            tela: crate::monitors::of_window(hwnd).0 as isize,
        }, barra));
    }
    lista
}

/// É uma janela de programa, das que entram no Alt+Tab, e não é nossa.
pub(crate) unsafe fn e_de_app(hwnd: HWND) -> bool {
    na_troca(hwnd, std::process::id())
}

/// A regra do Alt+Tab: visível, não escondida pelo Windows (outra área de trabalho, app
/// suspenso), sem dono ou marcada como janela de app, e não janela de ferramenta.
unsafe fn na_troca(hwnd: HWND, nosso: u32) -> bool {
    // Do mais barato ao mais caro: das centenas de janelas que existem, quase todas caem no começo.
    if !IsWindowVisible(hwnd).as_bool() {
        return false;
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let app = ex & WS_EX_APPWINDOW.0 != 0;
    let dono = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
    if (!dono.0.is_null() && !app) || (ex & WS_EX_TOOLWINDOW.0 != 0 && !app) || ex & WS_EX_NOACTIVATE.0 != 0 {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    // A janela de um jogo guardado não responde a ninguém: ela volta pelo quick resume, e não pela troca de janela.
    if pid == 0 || pid == nosso || crate::retomar::e_guardado(pid) || InternalGetWindowText(hwnd, &mut [0u16; 2]) == 0 || crate::monitors::is_shell(hwnd) {
        return false;
    }
    // As abas do Edge no Alt+Tab são janelas falsas do Explorer, uma por aba.
    let classe = classe_de(hwnd);
    if classe == "Windows.Internal.Shell.TabProxyWindow" || crate::game_session::janela_auxiliar(&classe) {
        return false;
    }
    !crate::monitors::encoberta(hwnd)
}

/// O clique passa por ela: um enfeite por cima da tela, e não um programa em que se vá.
pub unsafe fn atravessa(hwnd: HWND) -> bool {
    let as_duas = WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & as_duas == as_duas
}

/// DE QUEM É CADA JANELA, guardado. Isso não muda enquanto a janela vive, e perguntar ao Windows
/// abre o processo a cada vez. A chave leva o processo junto: o número de uma janela fechada é
/// usado de novo.
#[derive(Clone, Default)]
struct Dono {
    exe: String,
    aumid: Option<String>,
}
static DONOS: std::sync::Mutex<std::collections::BTreeMap<(usize, u32), Dono>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

fn guardado(chave: (usize, u32)) -> Dono {
    DONOS.lock().unwrap_or_else(|e| e.into_inner()).get(&chave).cloned().unwrap_or_default()
}

fn guardar(chave: (usize, u32), f: impl FnOnce(&mut Dono)) {
    let mut d = DONOS.lock().unwrap_or_else(|e| e.into_inner());
    if d.len() >= 256 {
        d.retain(|k, _| unsafe { IsWindow(HWND(k.0 as *mut _)).as_bool() });
    }
    f(d.entry(chave).or_default());
}

/// O executável do processo `pid`, dono desta janela, em minúsculas.
unsafe fn programa(hwnd: HWND, pid: u32) -> String {
    let chave = (hwnd.0 as usize, pid);
    let d = guardado(chave);
    if !d.exe.is_empty() {
        return d.exe;
    }
    let exe = exe_de(pid).to_lowercase();
    if !exe.is_empty() {
        guardar(chave, |d| d.exe = exe.clone());
    }
    exe
}

/// O nome do app para o Windows: o que a janela diz ou, no app da Loja, o do pacote.
unsafe fn nome_do_app(hwnd: HWND, pid: u32) -> String {
    let chave = (hwnd.0 as usize, pid);
    if let Some(a) = guardado(chave).aumid {
        return a;
    }
    let a = nome_na_janela(hwnd).or_else(|| nome_no_processo(pid)).unwrap_or_default();
    guardar(chave, |d| d.aumid = Some(a.clone()));
    a
}

unsafe fn nome_na_janela(hwnd: HWND) -> Option<String> {
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    nome_na_loja(&SHGetPropertyStoreForWindow::<_, IPropertyStore>(hwnd).ok()?)
}

/// O AppUserModelID guardado numa janela ou num atalho.
pub unsafe fn nome_na_loja(loja: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore) -> Option<String> {
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    let chave = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
    let nome = windows::core::BSTR::try_from(&loja.GetValue(&chave).ok()?).ok()?.to_string();
    (!nome.is_empty()).then_some(nome)
}

unsafe fn nome_no_processo(pid: u32) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let processo = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut nome = [0u16; 256];
    let mut n = nome.len() as u32;
    let ok = GetApplicationUserModelId(processo, &mut n, PWSTR(nome.as_mut_ptr())).is_ok();
    let _ = CloseHandle(processo);
    ok.then(|| String::from_utf16_lossy(&nome[..(n as usize).saturating_sub(1)]))
}

unsafe fn classe_de(hwnd: HWND) -> String {
    let mut classe = [0u16; 128];
    let n = GetClassNameW(hwnd, &mut classe).max(0) as usize;
    String::from_utf16_lossy(&classe[..n])
}

/// O PEDIDO DE ADMINISTRADOR ESPERANDO: quando quem pede está em segundo plano, o Windows
/// não abre o aviso, deixa só um botão piscando na barra dele. Com a barra escondida,
/// ninguém o via, e o instalador ficava parado para sempre.
pub unsafe fn pedido_de_admin(hwnd: HWND) -> bool {
    if classe_de(hwnd) != "$$$Secure UAP Dummy Window Class For Interim Dialog" {
        return false;
    }
    // A classe qualquer programa pode registrar; o processo não.
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let sistema = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    exe_de(pid).eq_ignore_ascii_case(&format!(r"{sistema}\System32\consent.exe"))
}

/// O próprio programa tirou a janela da barra de tarefas (minimizou para a bandeja, por exemplo)?
pub unsafe fn fora_da_barra(hwnd: HWND) -> bool {
    !GetPropW(hwnd, windows::core::w!("ITaskList_Deleted")).0.is_null()
}

/// O título que o Windows guarda. O `GetWindowText` pergunta à janela quando ela é deste processo, e a troca do
/// teclado, que corre noutra thread, ficaria presa a um laço ocupado do Matrix.
unsafe fn titulo_de(hwnd: HWND) -> String {
    let mut texto = [0u16; 256];
    let n = InternalGetWindowText(hwnd, &mut texto).max(0) as usize;
    String::from_utf16_lossy(&texto[..n]).trim().to_string()
}

/// O processo de quem é a janela. Os apps da Loja moram dentro de uma moldura do
/// ApplicationFrameHost: o ícone certo é o do app, que é a janela filha de outro processo.
pub(crate) unsafe fn dono_de_verdade(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if !programa(hwnd, pid).ends_with("applicationframehost.exe") {
        return pid;
    }
    let mut achado = (pid, pid);
    unsafe extern "system" fn filha(hwnd: HWND, l: LPARAM) -> BOOL {
        let achado = &mut *(l.0 as *mut (u32, u32));
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 && pid != achado.0 {
            achado.1 = pid;
            return false.into();
        }
        true.into()
    }
    let _ = EnumChildWindows(hwnd, Some(filha), LPARAM(&mut achado as *mut _ as isize));
    achado.1
}

pub(crate) unsafe fn exe_de(pid: u32) -> String {
    let Ok(processo) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
    let mut caminho = [0u16; 1024];
    let mut n = caminho.len() as u32;
    let ok = QueryFullProcessImageNameW(processo, PROCESS_NAME_WIN32, PWSTR(caminho.as_mut_ptr()), &mut n).is_ok();
    let _ = CloseHandle(processo);
    if ok { String::from_utf16_lossy(&caminho[..n as usize]) } else { String::new() }
}

/// O ícone do programa num quadrado RGBA (o lado e os pontos), para quem não tem outra arte.
pub(crate) fn icone_do_programa(exe: &str) -> Option<(u32, Vec<u8>)> {
    crate::covers::init_com();
    unsafe { icone_de(exe) }.map(|p| (LADO as u32, p))
}

/// O ícone grande do programa, em RGBA de 128 por 128 (o lado do cache de ícones).
/// O Shell entrega o ícone com o alfa já multiplicado: o cache guarda sem multiplicar.
unsafe fn icone_de(exe: &str) -> Option<Vec<u8>> {
    let caminho: Vec<u16> = exe.encode_utf16().chain(Some(0)).collect();
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(windows::core::PCWSTR(caminho.as_ptr()), None).ok()?;
    let bitmap = item.GetImage(SIZE { cx: LADO as i32, cy: LADO as i32 }, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).ok()?;
    let mut info = BITMAP::default();
    let lido = GetObjectW(bitmap, std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
    let (w, h) = (info.bmWidth.max(0) as usize, info.bmHeight.max(0) as usize);
    let mut bgra = vec![0u8; w * h * 4];
    let mut cabecalho = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let tela = GetDC(None);
    let linhas = if lido > 0 && w > 0 && h > 0 && w <= LADO * 2 && h <= LADO * 2 {
        GetDIBits(tela, bitmap, 0, h as u32, Some(bgra.as_mut_ptr() as *mut _), &mut cabecalho, DIB_RGB_COLORS)
    } else {
        0
    };
    ReleaseDC(None, tela);
    let _ = DeleteObject(bitmap);
    if linhas as usize != h || h == 0 {
        return None;
    }
    Some(quadrado(&bgra, w, h))
}

/// BGRA multiplicado, de qualquer tamanho até o dobro do lado, para RGBA direto no meio
/// do quadrado do cache. Ícone sem alfa nenhum (programa antigo) é opaco.
fn quadrado(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    let sem_alfa = bgra.chunks_exact(4).all(|p| p[3] == 0);
    let mut rgba = vec![0u8; LADO * LADO * 4];
    let (cw, ch) = (w.min(LADO), h.min(LADO));
    let (ox, oy) = ((LADO - cw) / 2, (LADO - ch) / 2);
    let (sx, sy) = ((w - cw) / 2, (h - ch) / 2);
    for y in 0..ch {
        for x in 0..cw {
            let o = ((sy + y) * w + sx + x) * 4;
            let d = ((oy + y) * LADO + ox + x) * 4;
            let a = if sem_alfa { 255 } else { bgra[o + 3] };
            let solta = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            rgba[d] = solta(bgra[o + 2]);
            rgba[d + 1] = solta(bgra[o + 1]);
            rgba[d + 2] = solta(bgra[o]);
            rgba[d + 3] = a;
        }
    }
    rgba
}

/// Leva uma janela de outro programa para a frente. A Vitrine está na frente quando
/// isto roda (a troca é dela), e é isso que deixa o Windows aceitar o pedido.
pub unsafe fn trazer(alvo: usize, propria: HWND) -> bool {
    let alvo = HWND(alvo as *mut _);
    if !IsWindow(alvo).as_bool() {
        return false;
    }
    if pedido_de_admin(alvo) {
        // A janela é do sistema e não aceita ser mexida; trocar para ela abre o aviso, que é
        // do Windows e quem responde é a pessoa.
        SwitchToThisWindow(alvo, true);
        return true;
    }
    // A frente trancada (`foco_trava`) também recusa este pedido, e o laço só a soltava depois dele.
    crate::foco_trava::liberar();
    // A Vitrine pode estar "sempre no topo" (por cima de um jogo em tela cheia): solta.
    let _ = SetWindowPos(propria, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    if IsIconic(alvo).as_bool() {
        // Sem esperar: um programa travado prenderia a Tungsten junto.
        let _ = ShowWindowAsync(alvo, SW_RESTORE);
    }
    /* COM UM DIÁLOGO ABERTO, É ELE QUE VEM: a janela de baixo está desligada, e trazer só ela
     * deixava o teclado sem dono. */
    let quem = Some(GetLastActivePopup(alvo)).filter(|h| IsWindowVisible(*h).as_bool() && IsWindowEnabled(*h).as_bool()).unwrap_or(alvo);
    let na_frente = || {
        let _ = SetForegroundWindow(quem);
        // Sem esperar pela resposta: um programa travado prenderia a Tungsten junto.
        let _ = SetWindowPos(quem, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    };
    na_frente();
    let veio = || {
        let raiz = GetAncestor(GetForegroundWindow(), GA_ROOT);
        raiz == alvo || raiz == quem
    };
    if !veio() && nossa(GetForegroundWindow()) {
        entrada_nossa();
        na_frente();
    }
    if !veio() && crate::encaixe::AGRESSIVO.load(std::sync::atomic::Ordering::Relaxed) {
        insistir(alvo);
    }
    veio()
}

unsafe fn nossa(janela: HWND) -> bool {
    let mut pid = 0u32;
    GetWindowThreadProcessId(janela, Some(&mut pid));
    pid != 0 && pid == GetCurrentProcessId()
}

/// O WINDOWS SÓ PASSA A FRENTE A QUEM RECEBEU A ÚLTIMA ENTRADA, e o controle não conta: logo depois
/// de abrir a Tungsten pelo mouse, a última entrada foi da área de trabalho. Aqui a Tungsten está na
/// frente, então um F24 (tecla que não existe no teclado) chega só a ela, e a última passa a ser dela.
unsafe fn entrada_nossa() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_F24].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0) {
        return;
    }
    let teclas = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, dwFlags: flags, ..Default::default() } } });
    SendInput(&teclas, std::mem::size_of::<INPUT>() as i32);
}

/// O que a pessoa escolheu e ainda tem de aparecer.
pub enum Esperado {
    Janela(usize),
    /// Um app que acabou de ser aberto: o executável (vazio num da Loja) e o nome dele.
    App { exe: String, nome: String },
}

/// O último pedido vale; o de antes para.
static VEZ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// O APP ESCOLHIDO CHEGA À FRENTE. Um pedido só não basta: o Windows recusa em silêncio, a janela
/// nasce atrás da Tungsten, e quem está no controle vê nada acontecer (e fica sem o mouse, que não
/// age nela). Enquanto a Tungsten continuar na frente, o pedido se repete; para quando o app fica lá,
/// quando a pessoa volta para a Tungsten ou no fim do prazo. Chamar ANTES de abrir: as janelas de
/// agora são as que já existiam.
pub fn garantir(esperado: Esperado, propria: HWND) {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
    let propria = propria.0 as usize;
    let havia: std::collections::HashSet<usize> = match esperado {
        Esperado::Janela(_) => Default::default(),
        Esperado::App { .. } => unsafe { listar(HWND::default()) }.iter().map(|j| j.hwnd).collect(),
    };
    let _ = std::thread::Builder::new().name("matrix-trazer".into()).spawn(move || unsafe {
        let inicio = Instant::now();
        let prazo = Duration::from_secs(if matches!(esperado, Esperado::Janela(_)) { 4 } else { 20 });
        let (mut fora_desde, mut pedidos) = (None, 0u32);
        while inicio.elapsed() < prazo {
            // De perto no começo, que é quando a pessoa está olhando; o prazo é só para desistir.
            std::thread::sleep(Duration::from_millis(if inicio.elapsed() < Duration::from_secs(3) { 30 } else { 100 }));
            if VEZ.load(Ordering::Acquire) != vez || !crate::mouse_controle::LIVRE.load(Ordering::Acquire) { return; }
            let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
            if frente.0 as usize != propria {
                // Outra janela na frente (a barra do console conta como nossa): se ficar, acabou.
                if frente.0.is_null() || nossa(frente) { fora_desde = None; continue; }
                if fora_desde.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(1) { continue; }
                if pedidos > 0 { crate::mouse_controle::registrar(&format!("o app veio depois de {pedidos} pedido(s) a mais")); }
                return;
            }
            fora_desde = None;
            let alvo = match &esperado {
                Esperado::Janela(h) => Some(*h),
                Esperado::App { exe, nome } => qual_janela(&listar(HWND::default()), exe, nome, &havia, inicio.elapsed()),
            };
            if let Some(alvo) = alvo {
                pedidos += 1;
                trazer(alvo, HWND(propria as *mut _));
            }
        }
        crate::mouse_controle::registrar(&format!("o app escolhido não apareceu na frente; {pedidos} pedido(s)"));
    });
}

/// A janela do app aberto: a que nasceu agora; senão, passado um instante, a que ele já tinha (o
/// programa que abre uma vez só).
fn qual_janela(janelas: &[Janela], exe: &str, nome: &str, havia: &std::collections::HashSet<usize>, passou: std::time::Duration) -> Option<usize> {
    let nome = nome.to_lowercase();
    let dele = |j: &&Janela| if exe.is_empty() { !nome.is_empty() && j.titulo.to_lowercase().contains(&nome) } else { j.icone.strip_prefix("app-icone:") == Some(exe) };
    janelas.iter().find(|j| !havia.contains(&j.hwnd) && dele(j))
        // O app da Loja não diz o executável, nem sempre o nome está no título, e há atalho que abre outro programa.
        .or_else(|| janelas.iter().find(|j| !havia.contains(&j.hwnd)))
        .or_else(|| janelas.iter().find(dele).filter(|_| passou >= std::time::Duration::from_millis(500)))
        .map(|j| j.hwnd)
}

/// O Windows recusou a frente: o caminho do Alt+Tab e, por fim, emprestar a fila de quem
/// está na frente. Nunca com uma das duas travada: as filas juntas travariam a Tungsten.
unsafe fn insistir(alvo: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    SwitchToThisWindow(alvo, true);
    let frente = GetForegroundWindow();
    if GetAncestor(frente, GA_ROOT) == alvo || frente.0.is_null() || IsHungAppWindow(frente).as_bool() || IsHungAppWindow(alvo).as_bool() {
        return;
    }
    let (eu, dela) = (GetCurrentThreadId(), GetWindowThreadProcessId(frente, None));
    if dela == 0 || dela == eu || !AttachThreadInput(eu, dela, true).as_bool() {
        return;
    }
    let _ = SetForegroundWindow(alvo);
    let _ = BringWindowToTop(alvo);
    let _ = AttachThreadInput(eu, dela, false);
}

/// O segundo X no mesmo app: o processo morre, sem perguntar nada. O Explorer (a área de
/// trabalho mora nele) e os processos do sistema ficam de fora.
pub fn forcar(alvo: usize) {
    let _ = std::thread::Builder::new().name("tungsten-forcar".into()).spawn(move || unsafe {
        let h = HWND(alvo as *mut _);
        if !IsWindow(h).as_bool() {
            return;
        }
        let pid = dono_de_verdade(h);
        let caminho = exe_de(pid);
        let nome = caminho.rsplit('\\').next().unwrap_or("").to_string();
        if !pode_forcar(&nome) {
            return;
        }
        if let Err(e) = crate::processos::encerrar(&nome, &[pid]) {
            eprintln!("barra: {nome} não morreu: {e}");
        }
        crate::wake::notify();
    });
}

pub(crate) fn pode_forcar(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    !n.is_empty() && !matches!(n.as_str(), "explorer.exe" | "applicationframehost.exe" | "consent.exe") && !crate::processos::protegido(&n)
}

pub unsafe fn existe(alvo: usize) -> bool {
    IsWindow(HWND(alvo as *mut _)).as_bool()
}

/// A janela está presa a uma pergunta dela (salvar?): um diálogo aberto, ou ela desligada por um.
pub unsafe fn pergunta(alvo: usize) -> bool {
    let h = HWND(alvo as *mut _);
    let dialogo = GetLastActivePopup(h);
    !IsWindowEnabled(h).as_bool() || (dialogo != h && !dialogo.0.is_null() && IsWindowVisible(dialogo).as_bool())
}

/// O pedido de fechar, o mesmo do X da janela: o programa ainda pode perguntar se salva.
pub unsafe fn fechar(alvo: usize) {
    let alvo = HWND(alvo as *mut _);
    if IsWindow(alvo).as_bool() {
        let _ = PostMessageW(alvo, WM_CLOSE, None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forcar_nunca_derruba_o_windows() {
        for n in ["explorer.exe", "Explorer.EXE", "ApplicationFrameHost.exe", "csrss.exe", "vitrine.exe", ""] {
            assert!(!pode_forcar(n), "{n}");
        }
        assert!(pode_forcar("firefox.exe"));
    }
    #[test]
    fn o_app_escolhido_e_a_janela_nova_ou_a_que_ele_ja_tinha() {
        let j = |hwnd, exe: &str, titulo: &str| Janela { hwnd, titulo: titulo.into(), icone: format!("app-icone:{exe}"), slot: -1, ..Default::default() };
        let havia = std::collections::HashSet::from([1, 2]);
        let (ja, espera) = (std::time::Duration::from_millis(200), std::time::Duration::from_secs(2));
        let l = [j(1, r"c:\a.exe", "Conta"), j(2, r"c:\b.exe", "Fotos do Windows"), j(3, r"c:\c.exe", "x"), j(4, r"c:\b.exe", "y")];
        assert_eq!(qual_janela(&l, r"c:\b.exe", "B", &havia, ja), Some(4));
        assert_eq!(qual_janela(&l[..3], r"c:\b.exe", "B", &havia, ja), Some(3));
        // Só a de antes: espera um instante pela nova.
        assert_eq!(qual_janela(&l[..2], r"c:\b.exe", "B", &havia, ja), None);
        assert_eq!(qual_janela(&l[..2], r"c:\b.exe", "B", &havia, espera), Some(2));
        assert_eq!(qual_janela(&l[..2], "", "Fotos", &havia, espera), Some(2));
        assert_eq!(qual_janela(&l[..2], "", "", &havia, espera), None);
    }
    #[test]
    fn o_icone_vai_para_o_meio_sem_o_alfa_multiplicado() {
        // 2x2 meio transparente: vermelho a 50% (multiplicado: 128).
        let px = [0u8, 0, 128, 128];
        let bgra: Vec<u8> = px.iter().copied().cycle().take(16).collect();
        let rgba = quadrado(&bgra, 2, 2);
        let meio = ((LADO / 2 - 1) * LADO + LADO / 2 - 1) * 4;
        assert_eq!(&rgba[meio..meio + 4], &[255, 0, 0, 128]);
        assert_eq!(&rgba[0..4], &[0, 0, 0, 0]);
        // Sem alfa nenhum: opaco.
        let rgba = quadrado(&[10, 20, 30, 0], 1, 1);
        let meio = (((LADO - 1) / 2) * LADO + (LADO - 1) / 2) * 4;
        assert_eq!(&rgba[meio..meio + 4], &[30, 20, 10, 255]);
    }
}
