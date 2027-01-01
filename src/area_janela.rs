//! As janelas da área de trabalho: o processo, o mouse, o teclado e o lugar delas atrás de todas.
//!
//! O CONTROLE chega como mouse e setas (`mouse_controle`): o A abre, o B é o botão direito, o direcional anda
//! pelos ícones e o Menu é o Enter.
use super::*;

/* ---------------- o processo ---------------- */

#[path = "area_soltar.rs"]
pub(super) mod soltar;

/// `--area PID [PASTA]`: dura o que durar o Matrix `PID`. Com PASTA (teste), as pastas são as de lá.
pub fn processo(pai: u32, teste: Option<PathBuf>) -> i32 {
    // Com poderes demais, não: daqui se abrem os programas da pessoa.
    if teste.is_none() && crate::elevacao::elevado() {
        eprintln!("area: não roda como administrador");
        return 3;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // O arrasto do Windows precisa do OLE inteiro.
        let _ = windows::Win32::System::Ole::OleInitialize(None);
        if pai != 0 {
            let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pai) else {
                eprintln!("area: o Matrix não está aberto");
                return 4;
            };
            let p = p.0 as usize;
            let _ = std::thread::Builder::new().name("matrix-area-pai".into()).stack_size(64 << 10).spawn(move || {
                WaitForSingleObject(HANDLE(p as *mut _), INFINITE);
                avisar(SAIR, 0);
                // Nem com um menu aberto ela fica por cima da do Windows sem o Matrix.
                std::thread::sleep(Duration::from_millis(700));
                std::process::exit(0);
            });
        }
        let pastas = teste.as_ref().map(|p| vec![p.join("pessoa"), p.join("todos")]);
        let arquivo = teste.map_or_else(|| crate::session_store::directory().join("area-de-trabalho.json"), |p| p.join("area.json"));
        if let Err(e) = montar(Area::nova(pastas, arquivo)) {
            eprintln!("area: não montou ({e})");
            return 2;
        }
        let ganchos = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_PARENTCHANGE, EVENT_OBJECT_PARENTCHANGE)].map(|(a, b)| SetWinEventHook(a, b, None, Some(aconteceu), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if !da_edicao(&m) {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        for g in ganchos {
            let _ = UnhookWinEvent(g);
        }
        desmontar();
    }
    0
}

/// Cria a janela que ouve o Windows e as das telas, e pede a primeira leitura.
pub(super) unsafe fn montar(area: Area) -> Result<()> {
    let instancia = GetModuleHandleW(None)?;
    let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
    let nome = HSTRING::from(CLASSE);
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(das_telas), hInstance: instancia.into(), lpszClassName: PCWSTR(nome.as_ptr()), hCursor: cursor, style: CS_DBLCLKS, ..Default::default() });
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(da_mestra), hInstance: instancia.into(), lpszClassName: MESTRE, ..Default::default() });
    // Nunca aparece, e não é só de mensagens: essas não ouvem a troca de tela nem a do papel de parede.
    let mestra = CreateWindowExW(WS_EX_TOOLWINDOW, MESTRE, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, instancia, None)?;
    MESTRA.store(mestra.0 as usize, Ordering::Release);
    BARRA_DE_NOVO.set(RegisterWindowMessageW(w!("TaskbarCreated")));
    AREA.with(|a| *a.borrow_mut() = Some(area));
    acertar_telas();
    com(|a| a.mandar(Trabalho::Lista));
    motor::vigiar_escolhas(|| avisar(ESCOLHAS, 0));
    ouvir_o_shell(mestra);
    Ok(())
}

pub(super) unsafe fn desmontar() {
    MESTRA.store(0, Ordering::Release);
    let telas = AREA.with(|a| a.borrow_mut().take()).map(|a| a.telas.iter().map(|t| t.hwnd).collect::<Vec<_>>());
    for h in telas.into_iter().flatten() {
        soltar::nao_receber(h);
        let _ = DestroyWindow(h);
    }
}

/// A Lixeira que enche ou esvazia, e os tipos de arquivo que mudam de programa.
unsafe fn ouvir_o_shell(h: HWND) {
    if let Ok(p) = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None) {
        let onde = SHChangeNotifyEntry { pidl: p, fRecursive: true.into() };
        SHChangeNotifyRegister(h, SHCNRF_ShellLevel | SHCNRF_InterruptLevel, (SHCNE_CREATE.0 | SHCNE_DELETE.0 | SHCNE_MKDIR.0 | SHCNE_RMDIR.0 | SHCNE_RENAMEITEM.0 | SHCNE_RENAMEFOLDER.0 | SHCNE_UPDATEDIR.0 | SHCNE_UPDATEITEM.0 | SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0) as i32, DO_SHELL, 1, &onde);
        CoTaskMemFree(Some(p as _));
    }
}

/* ---------------- as telas ---------------- */

/// Uma janela em cada monitor que está ligado agora.
pub(super) unsafe fn acertar_telas() {
    let agora = crate::monitors::list();
    if agora.is_empty() {
        return;
    }
    let mut velhas = com(|a| std::mem::take(&mut a.telas)).unwrap_or_default();
    let antes: Vec<(String, RECT, RECT, f32)> = velhas.iter().map(|t| (t.id.clone(), t.r, t.util, t.k)).collect();
    let mut novas: Vec<Tela> = Vec::new();
    for m in agora {
        let monitor = MonitorFromRect(&m.rect, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let util = if GetMonitorInfoW(monitor, &mut i).as_bool() { i.rcWork } else { m.rect };
        let (mut x, mut y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let k = x.max(48) as f32 / 96.;
        let (w, h) = (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top);
        match velhas.iter().position(|t| t.id == m.id) {
            Some(i) => {
                let mut t = velhas.remove(i);
                if t.r != m.rect {
                    // A imagem é do tamanho antigo: até a nova chegar, a cor.
                    (t.r, t.papel, t.pintura) = (m.rect, t.papel.map(|p| Papel { arquivos: Vec::new(), ..p }), None);
                    let _ = SetWindowPos(t.hwnd, None, m.rect.left, m.rect.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                }
                if t.k != k {
                    (t.k, t.letras) = (k, Letras::novas(k));
                }
                (t.util, t.principal) = (util, m.primary);
                novas.push(t);
            }
            None => {
                let ex = WS_EX_TOOLWINDOW;
                let nome = HSTRING::from(CLASSE);
                let Ok(j) = CreateWindowExW(ex, PCWSTR(nome.as_ptr()), w!(""), WS_POPUP | WS_CLIPCHILDREN, m.rect.left, m.rect.top, w, h, None, None, GetModuleHandleW(None).unwrap_or_default(), None) else { continue };
                // Cobre a tela, mas não é um programa em tela cheia: a barra e as notificações seguem.
                let _ = SetPropW(j, w!("NonRudeHWND"), HANDLE(1 as _));
                soltar::receber(j);
                let sim = BOOL(1);
                for a in [DWMWA_EXCLUDED_FROM_PEEK, DWMWA_TRANSITIONS_FORCEDISABLED] {
                    let _ = DwmSetWindowAttribute(j, a, &sim as *const _ as *const _, 4);
                }
                novas.push(Tela { hwnd: j, id: m.id, principal: m.primary, r: m.rect, util, k, papel: None, pintura: None, letras: Letras::novas(k), animada: false });
            }
        }
    }
    let sobram: Vec<HWND> = velhas.iter().map(|t| t.hwnd).collect();
    drop(velhas);
    let mudou = !novas.iter().map(|t| (&t.id, &t.r, &t.util, &t.k)).eq(antes.iter().map(|(a, b, c, d)| (a, b, c, d)));
    let edita = com(|a| {
        a.telas = novas;
        if mudou {
            (a.laco, a.arrasto) = (None, None);
            a.largar_caixa();
            a.assentar();
            a.acertar_seta();
            a.repintar_tudo();
            a.pedir_papel();
        }
        mudou && a.edicao.is_some()
    });
    for h in sobram {
        soltar::nao_receber(h);
        let _ = DestroyWindow(h);
    }
    if edita == Some(true) {
        acabar_edicao(false);
    }
    procurar_animados();
    aparecer();
}

/// Só depois de ter o papel de parede e a lista: antes disso a do Explorer está inteira embaixo.
unsafe fn aparecer() {
    let v = com(|a| {
        let pronta = a.a_vista || a.lista_lida && a.telas.iter().all(|t| t.papel.is_some());
        a.a_vista = pronta;
        a.telas.iter().map(|t| (t.hwnd, pronta && !t.animada)).collect::<Vec<_>>()
    });
    for (h, sim) in v.unwrap_or_default() {
        if sim != IsWindowVisible(h).as_bool() {
            if sim {
                ao_fundo(h);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
    acertar_altura(false);
}

fn classe(h: HWND) -> String {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut c) }.max(0) as usize;
    String::from_utf16_lossy(&c[..n])
}

fn do_explorer(h: HWND) -> bool {
    !h.0.is_null() && matches!(classe(h).as_str(), "Progman" | "WorkerW")
}

/// As janelas da área de trabalho do Explorer, com as que outros programas põem dentro delas.
unsafe fn as_do_explorer() -> Vec<HWND> {
    unsafe extern "system" fn uma(h: HWND, v: LPARAM) -> BOOL {
        if do_explorer(h) && IsWindowVisible(h).as_bool() {
            (*(v.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = Vec::new();
    let _ = EnumWindows(Some(uma), LPARAM(&mut v as *mut _ as isize));
    v
}

/// O PAPEL DE PAREDE ANIMADO de outro programa (o Wallpaper Engine) é uma janela dele dentro da do Explorer.
/// Na tela em que há uma, a nossa se esconde, e a área de trabalho ali é a do Windows.
unsafe fn procurar_animados() {
    unsafe extern "system" fn filha(h: HWND, v: LPARAM) -> BOOL {
        (*(v.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let mut achadas: Vec<(RECT, u32)> = Vec::new();
    let mut explorer = 0;
    GetWindowThreadProcessId(GetShellWindow(), Some(&mut explorer));
    for pai in as_do_explorer() {
        let mut v: Vec<HWND> = Vec::new();
        let _ = EnumChildWindows(pai, Some(filha), LPARAM(&mut v as *mut _ as isize));
        for h in v {
            let (mut pid, mut r) = (0, RECT::default());
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != 0 && pid != explorer && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() {
                achadas.push((r, pid));
            }
        }
    }
    let mudou = com(|a| {
        let mut mudou = false;
        for t in &mut a.telas {
            let animada = achadas.iter().any(|(r, _)| cobre_quase(r, &t.r));
            mudou |= animada != t.animada;
            t.animada = animada;
        }
        mudou
    });
    if mudou == Some(true) {
        aparecer();
        // Quando aquele programa fechar, a nossa volta.
        let mut pids: Vec<u32> = achadas.iter().map(|a| a.1).collect();
        pids.dedup();
        for pid in pids {
            if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                let p = p.0 as usize;
                let _ = std::thread::Builder::new().name("matrix-area-animado".into()).stack_size(64 << 10).spawn(move || {
                    WaitForSingleObject(HANDLE(p as *mut _), INFINITE);
                    let _ = CloseHandle(HANDLE(p as *mut _));
                    avisar(ANIMADO, 0);
                });
            }
        }
    }
}

/// `r` toma quase toda a tela `t`?
pub(super) fn cobre_quase(r: &RECT, t: &RECT) -> bool {
    let (w, h) = ((r.right.min(t.right) - r.left.max(t.left)).max(0) as i64, (r.bottom.min(t.bottom) - r.top.max(t.top)).max(0) as i64);
    w * h * 10 >= (t.right - t.left) as i64 * (t.bottom - t.top) as i64 * 9
}

/* ---------------- atrás de todas ---------------- */

/// Para o fundo, mas acima da área do Explorer: a `Progman` o Windows já mantém embaixo de tudo, e a `WorkerW`
/// que aparece com alguns papéis de parede, não. Nunca passa por cima de uma janela de programa.
pub(super) unsafe fn ao_fundo(h: HWND) {
    let por = |depois: HWND| {
        ERGUENDO.set(true);
        let _ = SetWindowPos(h, depois, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        ERGUENDO.set(false);
    };
    por(HWND_BOTTOM);
    let (mut dele, mut j) = (None, h);
    while let Ok(a) = GetWindow(j, GW_HWNDPREV) {
        if IsWindowVisible(a).as_bool() && !crate::monitors::encoberta(a) {
            if do_explorer(a) {
                dele = Some(a);
            } else if classe(a) != CLASSE {
                break;
            }
        }
        j = a;
    }
    if let Some(d) = dele {
        por(GetWindow(d, GW_HWNDPREV).unwrap_or(HWND_TOP));
    }
}

/// O WIN+D põe a área do Explorer por cima de tudo, e a nossa ficaria atrás dela. Enquanto a dele está na
/// frente, a nossa fica logo acima; quando outro programa volta, as duas descem.
pub(super) unsafe fn acertar_altura(mudou: bool) {
    let frente = GetForegroundWindow();
    let nossas = com(|a| a.telas.iter().filter(|_| a.a_vista).map(|t| (t.hwnd, t.animada, t.r)).collect::<Vec<_>>()).unwrap_or_default();
    let a_vista: Vec<(HWND, RECT)> = nossas.iter().filter(|t| !t.1).map(|t| (t.0, t.2)).collect();
    if a_vista.is_empty() {
        return;
    }
    if do_explorer(frente) {
        ERGUIDA.set(true);
        ERGUENDO.set(true);
        for (h, _) in &a_vista {
            // Logo acima da mais alta do Explorer, e não no topo de tudo.
            let Some(dele) = as_do_explorer().into_iter().next() else { break };
            let mut acima = GetWindow(dele, GW_HWNDPREV).unwrap_or_default();
            while a_vista.iter().any(|(n, _)| *n == acima) {
                acima = GetWindow(acima, GW_HWNDPREV).unwrap_or_default();
            }
            let _ = SetWindowPos(*h, if acima.0.is_null() { HWND_TOP } else { acima }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        ERGUENDO.set(false);
        /* As teclas vão para quem está na frente: um Delete ali cairia na área do Explorer, que ninguém vê.
         * Só quando a frente JÁ é da área de trabalho; de um programa ela nunca é tirada. */
        if mudou {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let h = a_vista.iter().find(|(_, r)| PtInRect(r, p).as_bool()).unwrap_or(&a_vista[0]).0;
            crate::barra_console::tomar_frente(h);
        }
    } else if ERGUIDA.get() && !a_vista.iter().any(|(h, _)| *h == frente) {
        ERGUIDA.set(false);
        for (h, _) in &a_vista {
            ao_fundo(*h);
        }
    }
}

/// Um programa em tela cheia na frente (um jogo, um filme, o próprio Matrix)?
unsafe fn em_tela_cheia() -> bool {
    let f = GetForegroundWindow();
    let (mut r, mut i) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
    if f.0.is_null() || crate::monitors::is_shell(f) || GetWindowRect(f, &mut r).is_err() || !GetMonitorInfoW(MonitorFromWindow(f, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
        return false;
    }
    crate::smooth::janelas::is_fullscreen_window(&classe(f), WINDOW_STYLE(GetWindowLongW(f, GWL_STYLE) as u32), IsZoomed(f).as_bool(), r, i.rcMonitor)
}

unsafe extern "system" fn aconteceu(_: HWINEVENTHOOK, evento: u32, h: HWND, objeto: i32, _: i32, _: u32, _: u32) {
    if evento == EVENT_OBJECT_PARENTCHANGE {
        // Uma janela que entrou na do Explorer.
        if objeto == 0 && do_explorer(GetParent(h).unwrap_or_default()) {
            avisar(ANIMADO, 0);
        }
        return;
    }
    acertar_altura(true);
    espiar::outra_na_frente();
    if com(|a| a.deve_lista || a.deve_papel || a.deve_telas || a.deve_caixas) == Some(true) && !em_tela_cheia() {
        pagar();
    }
}

/// O que ficou esperando a tela cheia acabar.
unsafe fn pagar() {
    let Some((lista, papel, telas, caixas)) = com(|a| (std::mem::take(&mut a.deve_lista), std::mem::take(&mut a.deve_papel), std::mem::take(&mut a.deve_telas), std::mem::take(&mut a.deve_caixas))) else { return };
    if telas {
        acertar_telas();
    }
    com(|a| {
        if lista {
            a.mandar(Trabalho::Lista);
        }
        if papel {
            a.pedir_papel();
        }
        if caixas {
            a.ler_caixas_sujas();
        }
    });
}

/// Agora, ou quando a tela cheia acabar. A primeira leitura não espera.
unsafe fn dever(qual: impl FnOnce(&mut Area)) {
    let espera = com(|a| a.a_vista) == Some(true) && em_tela_cheia();
    com(qual);
    if !espera {
        pagar();
    }
}

/// Variáveis de ambiente novas: o que se abrir daqui as leva.
unsafe fn ambiente_novo() {
    use windows::Win32::System::Environment::*;
    use windows::Win32::Security::TOKEN_QUERY;
    let (mut t, mut p) = (HANDLE::default(), std::ptr::null_mut());
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
        return;
    }
    if CreateEnvironmentBlock(&mut p, t, false).is_ok() {
        let mut de = p as *const u16;
        while *de != 0 {
            let linha = PCWSTR(de);
            let linha = linha.as_wide();
            if let Some(i) = linha.iter().skip(1).position(|c| *c == b'=' as u16).map(|i| i + 1).filter(|_| linha[0] != b'=' as u16) {
                let _ = SetEnvironmentVariableW(&HSTRING::from_wide(&linha[..i]).unwrap_or_default(), &HSTRING::from_wide(&linha[i + 1..]).unwrap_or_default());
            }
            de = de.add(linha.len() + 1);
        }
        let _ = DestroyEnvironmentBlock(p);
    }
    let _ = CloseHandle(t);
}

unsafe extern "system" fn da_mestra(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let esperar = |qual: usize, ms: u32| {
        SetTimer(h, qual, ms, None);
    };
    match m {
        WM_TIMER if wp.0 == RELOGIO_PROGRAMAS => soltar::demorou(),
        CHEGOU => {
            for v in std::mem::take(&mut *VOLTAS.lock().unwrap_or_else(|e| e.into_inner())) {
                match v {
                    Volta::Lista(l, e, c) => {
                        com(|a| a.chegou_lista(l, e, c));
                        batizar();
                    }
                    Volta::Papel(t, v) => drop(com(|a| a.chegou_papel(t, v))),
                    Volta::Caixa(c, v) => {
                        com(|a| a.chegou_caixa(c, v));
                        batizar();
                    }
                    Volta::Fez(f) => feito(f),
                    Volta::Soltou(n, f) => {
                        soltar::acabou(n);
                        feito(f);
                    }
                    Volta::Programas(n, r) => soltar::dos_programas(n, r),
                }
            }
            aparecer();
        }
        ICONE => {
            ICONES_NOVOS.store(false, Ordering::Release);
            com(Area::chegaram_icones);
        }
        PASTA => {
            if wp.0 == 1 {
                // Só a tentativa espaçada: uma pasta que não sabe avisar cairia e seria relida sem parar.
                com(|a| a.vigias.clear());
                de_novo();
            } else {
                esperar(RELOGIO_LISTA, 90);
            }
        }
        ESCOLHAS => {
            esperar(RELOGIO_LISTA, 150);
            esperar(RELOGIO_PAPEL, 250);
        }
        DO_SHELL if lp.0 as u32 & SHCNE_ASSOCCHANGED.0 != 0 => {
            com(|a| {
                a.icones = novos_icones();
                a.pedir_icones();
            });
        }
        DO_SHELL => esperar(RELOGIO_LIXEIRA, 400),
        ANIMADO => procurar_animados(),
        DA_CAIXA => drop(com(|a| a.caixa_mudou(wp.0 == 1))),
        WM_DISPLAYCHANGE => esperar(RELOGIO_TELAS, 200),
        WM_SETTINGCHANGE => {
            match SYSTEM_PARAMETERS_INFO_ACTION(wp.0 as u32) {
                SPI_SETDESKWALLPAPER => esperar(RELOGIO_PAPEL, 100),
                SPI_SETWORKAREA => esperar(RELOGIO_TELAS, 200),
                SPI_SETICONTITLELOGFONT | SPI_SETNONCLIENTMETRICS | SPI_SETICONMETRICS => {
                    com(|a| {
                        a.telas.iter_mut().for_each(|t| t.letras = Letras::novas(t.k));
                        a.repintar_tudo();
                    });
                }
                _ if lp.0 != 0 && PCWSTR(lp.0 as *const u16).to_string().is_ok_and(|s| s == "Environment") => ambiente_novo(),
                _ => {}
            }
            // O "um clique abre" muda por aqui também.
            com(|a| a.um_clique = um_clique());
        }
        WM_TIMER => {
            let _ = KillTimer(h, wp.0);
            match wp.0 {
                RELOGIO_LISTA | RELOGIO_LIXEIRA | RELOGIO_DE_NOVO => dever(|a| a.deve_lista = true),
                RELOGIO_PAPEL => dever(|a| a.deve_papel = true),
                RELOGIO_TELAS => dever(|a| a.deve_telas = true),
                RELOGIO_CAIXAS => dever(|a| a.deve_caixas = true),
                _ => {}
            }
        }
        SAIR | WM_CLOSE => PostQuitMessage(0),
        // O Explorer renasceu, e a janela dele com ele.
        _ if m != 0 && m == BARRA_DE_NOVO.get() => {
            for t in com(|a| a.telas.iter().map(|t| t.hwnd).collect::<Vec<_>>()).unwrap_or_default() {
                ao_fundo(t);
            }
            procurar_animados();
            acertar_altura(true);
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

/* ---------------- o que se faz ---------------- */

/// Abre com o programa de cada um, como o Explorer: os avisos do Windows são os mesmos.
fn abrir(caminhos: Vec<PathBuf>, tela: isize, verbo: Option<&'static str>) {
    let _ = std::thread::Builder::new().name("matrix-area-abre".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        for c in caminhos {
            let (arquivo, pasta) = (HSTRING::from(c.as_os_str()), HSTRING::from(c.parent().unwrap_or(Path::new("")).as_os_str()));
            let verbo = verbo.map(HSTRING::from);
            let mut i = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                // A janela nasce na tela em que se clicou, para quem deixa o Windows escolher.
                fMask: SEE_MASK_NOASYNC | SEE_MASK_HMONITOR,
                lpVerb: verbo.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
                lpFile: PCWSTR(arquivo.as_ptr()),
                lpDirectory: PCWSTR(pasta.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            i.Anonymous.hMonitor = HANDLE(tela as *mut _);
            crate::nascer::pedir_da_area(&c, tela);
            if let Err(e) = ShellExecuteExW(&mut i) {
                eprintln!("area: não abriu ({e})");
            }
        }
    });
}

/// `--area-propriedades CAMINHO`: a janela de propriedades carrega extensões de outros programas, e por isso
/// vive num processo só dela, que acaba quando ela fecha.
pub fn propriedades(caminho: &Path) -> i32 {
    unsafe extern "system" fn minha(h: HWND, v: LPARAM) -> BOOL {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let achou = pid == GetCurrentProcessId() && IsWindowVisible(h).as_bool();
        if achou {
            *(v.0 as *mut bool) = true;
        }
        (!achou).into()
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let arquivo = HSTRING::from(caminho.as_os_str());
        let mut i = SHELLEXECUTEINFOW { cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_INVOKEIDLIST, lpVerb: w!("properties"), lpFile: PCWSTR(arquivo.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        if ShellExecuteExW(&mut i).is_err() {
            return 1;
        }
        let nasceu = Instant::now();
        let mut vista = false;
        loop {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let mut ha = false;
            let _ = EnumWindows(Some(minha), LPARAM(&mut ha as *mut _ as isize));
            vista |= ha;
            if !ha && (vista || nasceu.elapsed() > Duration::from_secs(20)) {
                return 0;
            }
            MsgWaitForMultipleObjectsEx(None, 250, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

fn pedir(p: acoes::Pedido) {
    // O andamento não tem onde aparecer aqui; a pergunta do Windows, quando há, é uma janela dele.
    acoes::fazer(p, |_| (), |f| entregar(Volta::Fez(f)));
}

unsafe fn feito(f: Fim) {
    // O que se criou chega pela pasta logo depois deste aviso.
    let h = com(|a| {
        if let Some(p) = &mut a.perto {
            p.1 = Instant::now() + Duration::from_secs(3);
        }
        if let Some(p) = &mut a.cx.perto {
            p.1 = Instant::now() + Duration::from_secs(3);
        }
        a.mandar(Trabalho::Lista);
        a.telas.first().map(|t| t.hwnd)
    });
    if f == Fim::Falhou || f == Fim::SemDireitos {
        MessageBoxW(h.flatten().unwrap_or_default(), w!("O Windows não conseguiu fazer isso."), w!("Área de trabalho"), MB_OK | MB_ICONWARNING);
    }
}

fn da_pessoa(a: &Area) -> Option<PathBuf> {
    a.pastas.clone().unwrap_or_else(motor::pastas).into_iter().next()
}

/// A pasta que recebe o que se pede agora: a da caixa em que se está, ou a da área. Numa caixa de ícones soltos,
/// o que chegar fica nela.
fn destino(a: &mut Area, ate: Duration) -> Option<PathBuf> {
    let caixa = a.caixa_do_pedido();
    let pasta = caixa.and_then(|id| a.pasta_da(id));
    a.cx.perto = caixa.filter(|_| pasta.is_none()).map(|id| (id, Instant::now() + ate));
    pasta.or_else(|| da_pessoa(a))
}

unsafe fn copiar(h: HWND, mover: bool) {
    let Some(v) = com(|a| a.arquivos_escolhidos()).filter(|v| !v.is_empty()) else { return };
    if acoes::por_na_area(h, &v, mover) {
        com(|a| {
            let antes = std::mem::take(&mut a.recortados.0);
            if mover {
                a.recortados = (v.iter().map(|c| motor::chave_de(c)).collect(), acoes::numero_da_area());
            }
            a.repintar_estes(antes.iter().chain(&a.recortados.0));
        });
    }
}

/// Cola na pasta da pessoa. `casa`: perto de onde.
unsafe fn colar(h: HWND, casa: Option<Casa>) {
    let Some((itens, mover)) = acoes::da_area(h) else { return };
    let numero = acoes::numero_da_area();
    let Some(para) = com(|a| {
        a.perto = Some((casa.unwrap_or_else(|| a.casa_do_foco()), Instant::now() + Duration::from_secs(3600)));
        let antes = std::mem::take(&mut a.recortados.0);
        a.repintar_estes(&antes);
        destino(a, Duration::from_secs(3600))
    }).flatten() else { return };
    let quem = h.0 as usize;
    let p = acoes::Pedido { fazer: if mover { Fazer::Mover } else { Fazer::Copiar }, itens, para, nome: OsString::new() };
    acoes::fazer(p, |_| (), move |f| {
        if mover && f == Fim::Feito {
            acoes::esvaziar_a_area(HWND(quem as *mut _), numero);
        }
        entregar(Volta::Fez(f));
    });
}

fn lixeira() {
    let v = com(|a| a.arquivos_escolhidos()).unwrap_or_default();
    if !v.is_empty() {
        pedir(acoes::Pedido { fazer: Fazer::Lixeira, itens: v, para: PathBuf::new(), nome: OsString::new() });
    }
}

pub(super) fn nova_pasta(casa: Option<Casa>) {
    let para = com(|a| {
        a.perto = Some((casa.unwrap_or_else(|| a.casa_do_foco()), Instant::now() + Duration::from_secs(60)));
        a.batizar = Some(Instant::now());
        destino(a, Duration::from_secs(60))
    });
    if let Some(para) = para.flatten() {
        pedir(acoes::Pedido { fazer: Fazer::Pasta, itens: Vec::new(), para, nome: "Nova pasta".into() });
    }
}

/// A pasta que acabou de ser criada daqui recebe o nome.
unsafe fn batizar() {
    let sim = com(|a| {
        let nova = a.batizar.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) && a.escolhidos.len() == 1 && a.escolhidas().first().is_some_and(|c| c.pasta && c.nome.starts_with("Nova pasta"));
        if nova {
            a.batizar = None;
        }
        nova
    });
    if sim == Some(true) {
        editar();
    }
}

unsafe fn abrir_escolhidos(verbo: Option<&'static str>) {
    let Some((v, tela, h)) = com(|a| {
        let v: Vec<PathBuf> = a.escolhidas().iter().map(|c| c.caminho.clone()).collect();
        let t = a.foco.as_ref().and_then(|f| a.canto(f)).map_or(0, |c| c.0);
        let h = a.telas.get(t).map(|t| t.hwnd).unwrap_or_default();
        (v, MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize, h)
    }) else { return };
    // Um Ctrl+A seguido de Enter abriria a área inteira.
    if v.len() > 15 && MessageBoxW(h, &HSTRING::from(format!("Abrir os {} de uma vez?", v.len())), w!("Área de trabalho"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) != IDYES {
        return;
    }
    if !v.is_empty() {
        abrir(v, tela, verbo);
    }
}

unsafe fn ver_propriedades() {
    let v = com(|a| a.escolhidas().iter().take(5).map(|c| c.especial.map_or(c.caminho.clone(), |i| format!("::{}", motor::ESPECIAIS[i].clsid).into())).collect::<Vec<PathBuf>>()).unwrap_or_default();
    for c in v {
        if let Ok(eu) = std::env::current_exe() {
            let _ = std::process::Command::new(eu).arg(ARG_PROPRIEDADES).arg(c).spawn();
        }
    }
}

impl Area {
    fn casa_do_foco(&self) -> Casa {
        self.foco.as_ref().and_then(|f| self.onde.get(f)).copied().unwrap_or(Casa { tela: self.grades.iter().position(|g| g.principal).unwrap_or(0), c: 0, l: 0 })
    }
}

/* ---------------- o menu ---------------- */

const M_ABRIR: u32 = 1;
const M_ADMIN: u32 = 2;
const M_RECORTAR: u32 = 3;
const M_COPIAR: u32 = 4;
const M_COLAR: u32 = 5;
const M_NOME: u32 = 6;
const M_LIXEIRA: u32 = 7;
const M_PROPRIEDADES: u32 = 8;
const M_PASTA: u32 = 9;
const M_ATUALIZAR: u32 = 10;
const M_POR_NOME: u32 = 11;
const M_POR_TIPO: u32 = 12;
const M_POR_DATA: u32 = 13;
const M_TELA: u32 = 14;
const M_PAPEL: u32 = 15;
const M_ESVAZIAR: u32 = 16;
const M_ONDE: u32 = 17;
const M_TODOS: u32 = 18;
const M_MAIS: u32 = 19;
const M_ESPIAR: u32 = 20;
const M_CAIXA_NOVA: u32 = 21;
const M_CAIXA_PASTA: u32 = 22;
const M_CAIXAS_VER: u32 = 23;
const M_CAIXA_NOME: u32 = 24;
const M_CAIXA_FECHAR: u32 = 25;
const M_CAIXA_ABRIR: u32 = 26;
const M_CAIXA_DESFAZER: u32 = 27;
const M_JUNTAR: u32 = 28;
const M_MOSTRAR: u32 = 29;
const M_TIRAR: u32 = 30;

/// O que o menu oferece agora: (comando, texto, vale). Texto vazio é a linha que separa.
pub(super) fn opcoes(a: &Area, ha_para_colar: bool) -> Vec<(u32, &'static str, bool)> {
    let v = a.escolhidas();
    if let Some(x) = a.cx.menu.and_then(|id| a.cx.guardadas.uma(id)).filter(|_| v.is_empty()) {
        let mut m = vec![(M_CAIXA_NOME, "Mudar o nome da caixa", true), (M_CAIXA_FECHAR, if x.fechada { "Desenrolar a caixa" } else { "Enrolar a caixa" }, true)];
        let de_pasta = matches!(x.dentro, caixas::Dentro::Pasta(_));
        if de_pasta {
            m.push((M_CAIXA_ABRIR, "Abrir esta pasta", true));
        }
        m.extend([(0, "", true), (M_PASTA, "Nova pasta\tCtrl+Shift+N", true), (M_COLAR, "Colar\tCtrl+V", ha_para_colar), (0, "", true)]);
        if !de_pasta {
            m.extend([(M_POR_NOME, "Arrumar por nome", true), (M_POR_TIPO, "Arrumar por tipo", true), (M_POR_DATA, "Arrumar por data", true)]);
        }
        m.extend([(M_TODOS, "Escolher tudo\tCtrl+A", true), (0, "", true), (M_CAIXAS_VER, "Esconder as caixas", true), (M_CAIXA_DESFAZER, "Desfazer a caixa", true)]);
        return m;
    }
    if v.is_empty() {
        let mut m = a.menu_do_vazio(ha_para_colar);
        let ver = (!a.cx.guardadas.v.is_empty()).then_some((M_CAIXAS_VER, if a.cx.guardadas.escondidas { "Mostrar as caixas" } else { "Esconder as caixas" }, true));
        let i = m.iter().position(|o| o.0 == M_POR_NOME).unwrap_or(m.len());
        m.splice(i..i, [(M_CAIXA_NOVA, "Nova caixa", true), (M_CAIXA_PASTA, "Nova caixa com uma pasta…", true)].into_iter().chain(ver).chain([(0, "", true)]));
        return m;
    }
    let um = v.len() == 1;
    let mut m = vec![(M_ABRIR, "Abrir\tEnter", true)];
    if um {
        m.push((M_ESPIAR, "Espiar\tEspaço", true));
    }
    if um && matches!(v[0].ext.as_str(), "exe" | "lnk" | "bat" | "cmd" | "msc") {
        m.push((M_ADMIN, "Abrir como administrador", true));
    }
    if um && v[0].ext == "lnk" {
        m.push((M_ONDE, "Abrir o local do arquivo", true));
    }
    if um && v[0].especial == Some(LIXEIRA) {
        m.push((M_ESVAZIAR, "Esvaziar a Lixeira", a.cheia));
    }
    if v.iter().any(|c| c.especial.is_none()) {
        m.extend([(0, "", true), (M_RECORTAR, "Recortar\tCtrl+X", true), (M_COPIAR, "Copiar\tCtrl+C", true), (0, "", true), (M_NOME, "Mudar o nome\tF2", um), (M_LIXEIRA, "Mandar para a Lixeira\tDel", true)]);
    }
    m.push((0, "", true));
    if !a.da_area_mesmo().is_empty() {
        m.push((M_JUNTAR, "Juntar numa caixa nova", true));
        if v.iter().any(|c| a.caixa_de(&c.chave).is_some_and(|id| a.pasta_da(id).is_none())) {
            m.push((M_TIRAR, "Tirar da caixa", true));
        }
    }
    if um && v[0].pasta {
        m.push((M_MOSTRAR, "Mostrar numa caixa", true));
    }
    if v.iter().any(|c| c.especial.is_none()) {
        m.push((M_MAIS, "Mais opções…", true));
    }
    m.extend([(M_PROPRIEDADES, "Propriedades\tAlt+Enter", v.len() <= 5)]);
    m
}

impl Area {
    fn menu_do_vazio(&self, ha_para_colar: bool) -> Vec<(u32, &'static str, bool)> {
        vec![(M_PASTA, "Nova pasta\tCtrl+Shift+N", true), (M_COLAR, "Colar\tCtrl+V", ha_para_colar), (0, "", true), (M_POR_NOME, "Arrumar por nome", true), (M_POR_TIPO, "Arrumar por tipo", true), (M_POR_DATA, "Arrumar por data", true), (0, "", true), (M_TODOS, "Escolher tudo\tCtrl+A", true), (M_ATUALIZAR, "Atualizar\tF5", true), (0, "", true), (M_TELA, "Configurações de tela", true), (M_PAPEL, "Papel de parede", true), (M_MAIS, "Mais opções…", true)]
    }
}

/// O menu do Windows escuro, como o resto do Matrix.
pub(crate) unsafe fn menu_escuro() {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    static UMA: std::sync::Once = std::sync::Once::new();
    UMA.call_once(|| {
        let Ok(u) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        // Sem nome na biblioteca: o Explorer as chama pelo número. Sem elas o menu é o claro.
        if let (Some(modo), Some(vale)) = (GetProcAddress(u, PCSTR(135 as _)), GetProcAddress(u, PCSTR(136 as _))) {
            const SEMPRE_ESCURO: i32 = 2;
            std::mem::transmute::<_, unsafe extern "system" fn(i32) -> i32>(modo)(SEMPRE_ESCURO);
            std::mem::transmute::<_, unsafe extern "system" fn()>(vale)();
        }
    });
}

unsafe fn menu(h: HWND, onde: POINT) {
    let ha = acoes::ha_na_area();
    let mut p = onde;
    let _ = ScreenToClient(h, &mut p);
    espiar::fechar();
    let Some(v) = com(|a| {
        a.cx.menu = a.tela_de(h).and_then(|t| a.caixa_em(t, (p.x, p.y)));
        opcoes(a, ha)
    }) else { return };
    let itens = com(|a| a.arquivos_escolhidos()).unwrap_or_default();
    menu_escuro();
    let Ok(m) = CreatePopupMenu() else { return };
    for (id, texto, vale) in v {
        let _ = match texto {
            "" => AppendMenuW(m, MF_SEPARATOR, 0, None),
            t => AppendMenuW(m, if vale { MF_STRING } else { MF_GRAYED }, id as usize, &HSTRING::from(t)),
        };
    }
    let _ = SetForegroundWindow(h);
    let qual = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, onde.x, onde.y, h, None).0 as u32;
    let _ = DestroyMenu(m);
    let caixa = com(|a| a.cx.menu).flatten();
    let casa = com(|a| {
        let t = a.telas.iter().position(|t| t.hwnd == h)?;
        let (c, l) = a.grades.get(t)?.casa_em(p.x as f32, p.y as f32);
        Some(Casa { tela: t, c, l })
    }).flatten();
    let tela = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize;
    match qual {
        M_ABRIR => abrir_escolhidos(None),
        M_ADMIN => abrir_escolhidos(Some("runas")),
        M_RECORTAR => copiar(h, true),
        M_COPIAR => copiar(h, false),
        M_COLAR => colar(h, casa),
        M_NOME => editar(),
        M_LIXEIRA => lixeira(),
        M_PROPRIEDADES => ver_propriedades(),
        M_PASTA => nova_pasta(casa),
        M_ATUALIZAR => atualizar(),
        M_POR_NOME | M_POR_TIPO | M_POR_DATA => {
            let por = match qual {
                M_POR_TIPO => Arrumar::Tipo,
                M_POR_DATA => Arrumar::Data,
                _ => Arrumar::Nome,
            };
            match caixa {
                Some(id) => drop(com(|a| a.arrumar_caixa(id, por))),
                None => arrumar(por),
            }
        }
        M_ESPIAR => espiar::alternar(),
        M_CAIXA_NOVA => nova_caixa(h, casa, "Nova caixa".into(), caixas::Dentro::Soltos(Vec::new())),
        M_CAIXA_PASTA => {
            if let Some(p) = escolher_pasta(h) {
                caixa_da_pasta(h, casa, p);
            }
        }
        M_MOSTRAR => {
            if let Some(p) = itens.into_iter().next() {
                caixa_da_pasta(h, casa, p);
            }
        }
        M_JUNTAR => {
            let v = com(|a| a.da_area_mesmo()).unwrap_or_default();
            nova_caixa(h, casa, "Nova caixa".into(), caixas::Dentro::Soltos(v));
        }
        M_TIRAR => {
            com(|a| {
                let v = a.da_area_mesmo();
                a.tirar_das_caixas(&v);
            });
        }
        M_CAIXAS_VER => drop(com(Area::ver_ou_esconder)),
        M_CAIXA_NOME => caixa.into_iter().for_each(|id| editar_caixa(id)),
        M_CAIXA_FECHAR => drop(com(|a| caixa.map(|id| a.abrir_ou_fechar(id)))),
        M_CAIXA_ABRIR => {
            if let Some(p) = com(|a| caixa.and_then(|id| a.pasta_da(id))).flatten() {
                abrir(vec![p], tela, None);
            }
        }
        M_CAIXA_DESFAZER => drop(com(|a| caixa.map(|id| a.desfazer_caixa(id)))),
        M_TELA => abrir(vec!["ms-settings:display".into()], tela, None),
        M_PAPEL => abrir(vec!["ms-settings:personalization-background".into()], tela, None),
        // Quem pergunta antes é o Windows.
        M_ESVAZIAR => {
            let _ = std::thread::Builder::new().name("matrix-area-lixeira".into()).spawn(|| {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let _ = SHEmptyRecycleBinW(None, None, 0);
            });
        }
        M_ONDE => {
            if let Some(c) = itens.into_iter().next() {
                onde_esta(c);
            }
        }
        M_TODOS => todos(),
        M_MAIS => soltar::mais_opcoes(h, itens, onde),
        _ => {}
    }
    com(|a| a.cx.menu = None);
}

/// Cria a caixa e já pede o nome dela.
unsafe fn nova_caixa(h: HWND, casa: Option<Casa>, nome: String, dentro: caixas::Dentro) {
    let pede_nome = matches!(dentro, caixas::Dentro::Soltos(_));
    let id = com(|a| {
        let casa = casa.unwrap_or_else(|| a.casa_do_foco());
        a.nova_caixa(casa, nome, dentro)
    });
    match id {
        Some(Some(id)) if pede_nome => editar_caixa(id),
        Some(None) => drop(MessageBoxW(h, w!("Não há espaço livre para uma caixa nesta tela."), w!("Área de trabalho"), MB_OK | MB_ICONINFORMATION)),
        _ => {}
    }
}
unsafe fn caixa_da_pasta(h: HWND, casa: Option<Casa>, p: PathBuf) {
    let nome = p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    nova_caixa(h, casa, nome, caixas::Dentro::Pasta(p));
}

/// A janela do Windows para escolher uma pasta.
unsafe fn escolher_pasta(h: HWND) -> Option<PathBuf> {
    let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
    let _ = d.SetTitle(w!("A pasta que a caixa vai mostrar"));
    // Desistir também volta como erro.
    d.Show(h).ok()?;
    let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    s.map(PathBuf::from)
}

/// O nome de uma caixa, escrito no lugar dele.
pub(super) unsafe fn editar_caixa(id: u32) {
    acabar_edicao(false);
    let Some(Some((pai, r, fonte, nome))) = com(|a| {
        let (t, r) = a.lugar_do_titulo(id)?;
        Some((a.telas[t].hwnd, r, a.telas[t].letras.fonte, a.nome_da_caixa(id)?))
    }) else { return };
    let estilo = WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | (ES_CENTER | ES_AUTOHSCROLL) as u32);
    let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(&nome), estilo, r.left, r.top, r.right - r.left, r.bottom - r.top, pai, None, GetModuleHandleW(None).unwrap_or_default(), None) else { return };
    SendMessageW(e, WM_SETFONT, WPARAM(fonte.0 as usize), LPARAM(1));
    // `EM_LIMITTEXT` e `EM_SETSEL`: tudo escolhido, pronto para escrever por cima.
    SendMessageW(e, 0xC5, WPARAM(80), LPARAM(0));
    SendMessageW(e, 0xB1, WPARAM(0), LPARAM(-1));
    com(|a| {
        a.edicao = Some(Edicao { h: e, chave: caixas::chave_da_caixa(id), antes: nome, escondida: String::new() });
        a.repintar_caixa(id);
    });
    let _ = SetFocus(e);
}

/// A pasta do programa de um atalho, com ele escolhido.
fn onde_esta(atalho: PathBuf) {
    let _ = std::thread::Builder::new().name("matrix-area-onde".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let alvo = || -> Result<()> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.cast::<IPersistFile>()?.Load(&HSTRING::from(atalho.as_os_str()), STGM_READ)?;
            let p = l.GetIDList()?;
            let r = SHOpenFolderAndSelectItems(p, None, 0);
            CoTaskMemFree(Some(p as _));
            r
        };
        if let Err(e) = alvo() {
            eprintln!("area: o atalho não diz onde está ({e})");
        }
    });
}

fn atualizar() {
    com(|a| {
        a.icones = novos_icones();
        a.pedir_icones();
        a.repintar_tudo();
        a.mandar(Trabalho::Lista);
        a.pedir_papel();
    });
}

fn arrumar(por: Arrumar) {
    com(|a| {
        motor::arrumar(&a.coisas, &mut a.onde, &a.grades, &mut a.guardado, por);
        a.guardar();
        a.repintar_tudo();
    });
}

/// Os da caixa em que se está, ou os soltos na área: um Delete depois disto nunca leva o que não se vê junto.
fn todos() {
    com(|a| {
        let caixa = a.caixa_do_pedido();
        let v = a.coisas.iter().filter(|c| a.caixa_de(&c.chave) == caixa && a.alcanca(&c.chave)).map(|c| c.chave.clone()).collect();
        a.trocar_escolha(v);
    });
}

/* ---------------- mudar o nome ---------------- */

pub(super) unsafe fn editar() {
    let Some(Some((pai, r, fonte, texto, chave, escondida, sem_ext))) = com(|a| {
        let c = a.escolhidas().into_iter().next().filter(|c| a.escolhidos.len() == 1 && c.especial.is_none())?.clone();
        let (t, x, y) = a.canto(&c.chave)?;
        let n = a.lugar_do_nome(t, &c);
        let todo = c.caminho.file_name()?.to_string_lossy().into_owned();
        // Um nome que não é texto válido não volta igual da caixa.
        c.caminho.file_name()?.to_str()?;
        let escondida = todo.strip_prefix(&c.nome).unwrap_or_default().to_string();
        let sem_ext = if c.pasta || !escondida.is_empty() { c.nome.encode_utf16().count() } else { c.nome.rfind('.').filter(|i| *i > 0).map_or(c.nome.encode_utf16().count(), |i| c.nome[..i].encode_utf16().count()) };
        let tela = &a.telas[t];
        let r = RECT { left: x + n.left, top: y + n.top, right: x + n.right, bottom: y + n.top + (n.bottom - n.top).max(tela.letras.linha * 3) };
        Some((tela.hwnd, r, tela.letras.fonte, c.nome.clone(), c.chave.clone(), escondida, sem_ext))
    }) else { return };
    acabar_edicao(false);
    let estilo = WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | (ES_CENTER | ES_MULTILINE | ES_AUTOVSCROLL) as u32);
    let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(&texto), estilo, r.left, r.top, r.right - r.left, r.bottom - r.top, pai, None, GetModuleHandleW(None).unwrap_or_default(), None) else { return };
    const EM_LIMITTEXT: u32 = 0xC5;
    const EM_SETSEL: u32 = 0xB1;
    SendMessageW(e, WM_SETFONT, WPARAM(fonte.0 as usize), LPARAM(1));
    SendMessageW(e, EM_LIMITTEXT, WPARAM(255), LPARAM(0));
    // O nome sem a extensão, pronto para escrever por cima.
    SendMessageW(e, EM_SETSEL, WPARAM(0), LPARAM(sem_ext as isize));
    com(|a| {
        a.edicao = Some(Edicao { h: e, chave: chave.clone(), antes: texto, escondida });
        a.repintar(&chave);
    });
    let _ = SetFocus(e);
}

/// Fecha a caixa do nome; `vale`: muda o nome. Se o nome não serve, ela fica aberta e diz por quê.
pub(super) unsafe fn acabar_edicao(vale: bool) {
    let Some(Some((h, chave, antes, escondida))) = com(|a| a.edicao.as_ref().map(|e| (e.h, e.chave.clone(), e.antes.clone(), e.escondida.clone()))) else { return };
    let mut b = vec![0u16; 600];
    let n = GetWindowTextW(h, &mut b).max(0) as usize;
    let texto = String::from_utf16_lossy(&b[..n]).replace(['\r', '\n'], "");
    let mut novo = None;
    let da_caixa = caixas::id_da_chave(&chave);
    if let Some(id) = da_caixa {
        com(|a| {
            a.edicao = None;
            a.batizar_caixa(id, if vale { &texto } else { "" });
        });
    } else if vale && texto != antes && !texto.trim().is_empty() {
        match acoes::nome_serve(&format!("{}{escondida}", texto.trim_end_matches(['.', ' ']))) {
            Ok(n) => novo = Some(n),
            Err(porque) => {
                // Fora da edição, o aviso tira o foco da caixa e isto se chamaria de novo.
                let e = com(|a| a.edicao.take()).flatten();
                MessageBoxW(GetParent(h).unwrap_or_default(), &HSTRING::from(porque), w!("Mudar o nome"), MB_OK | MB_ICONINFORMATION);
                com(|a| a.edicao = e);
                let _ = SetFocus(h);
                return;
            }
        }
    }
    let caminho = com(|a| {
        a.edicao = None;
        a.repintar(&chave);
        a.coisa(&chave).map(|c| c.caminho.clone())
    }).flatten();
    let pai = GetParent(h).unwrap_or_default();
    let tinha = GetFocus() == h;
    let _ = DestroyWindow(h);
    if tinha {
        let _ = SetFocus(pai);
    }
    if let (Some(novo), Some(c)) = (novo, caminho) {
        com(|a| {
            // A casa vai com ele, e ele chega escolhido.
            let para = motor::chave_de(&c.with_file_name(&novo));
            if let Some(casa) = a.onde.get(&chave).copied() {
                a.guardado.renomear(&chave, &para);
                a.perto = Some((casa, Instant::now() + Duration::from_secs(30)));
                a.guardar();
            }
            a.renomear_na_caixa(&chave, &para);
        });
        pedir(acoes::Pedido { fazer: Fazer::Nome, itens: vec![c], para: PathBuf::new(), nome: novo.into() });
    }
}

/// Enter e Esc na caixa do nome.
unsafe fn da_edicao(m: &MSG) -> bool {
    if m.message != WM_KEYDOWN || com(|a| a.edicao.as_ref().is_some_and(|e| e.h == m.hwnd)) != Some(true) {
        return false;
    }
    match VIRTUAL_KEY(m.wParam.0 as u16) {
        VK_RETURN => acabar_edicao(true),
        VK_ESCAPE => acabar_edicao(false),
        VK_TAB => {}
        _ => return false,
    }
    true
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32)
}

fn apertada(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

impl Area {
    fn tela_de(&self, h: HWND) -> Option<usize> {
        self.telas.iter().position(|t| t.hwnd == h)
    }

    pub(super) fn desceu(&mut self, t: usize, p: (i32, i32), ctrl: bool, shift: bool) {
        let na_tela = POINT { x: p.0 + self.telas[t].r.left, y: p.1 + self.telas[t].r.top };
        match self.em(t, p) {
            Some(c) => {
                let ja = self.escolhidos.contains(&c);
                if !ja || ctrl || shift {
                    self.escolher(&c, ctrl, shift);
                }
                self.focar(Some(c.clone()), false);
                if self.escolhidos.contains(&c) {
                    self.arrasto = Some(Arrasto { chave: c, de: na_tela, ate: na_tela, andou: false, so_este: ja && !ctrl && !shift });
                }
            }
            None if self.pegar_caixa(t, p) => {}
            None => {
                let antes = if ctrl { self.escolhidos.clone() } else { HashSet::new() };
                self.trocar_escolha(antes.clone());
                self.focar(None, false);
                self.ancora = None;
                self.laco = Some(Laco { tela: t, de: p, ate: p, antes, caixa: self.caixa_em(t, p) });
            }
        }
    }

    pub(super) fn moveu(&mut self, t: usize, p: (i32, i32)) {
        if self.mexendo() {
            return self.mexer(POINT { x: p.0 + self.telas[t].r.left, y: p.1 + self.telas[t].r.top });
        }
        if let Some(l) = self.laco.as_mut() {
            let era = faixa(l.de, l.ate);
            l.ate = p;
            let (tela, r, caixa) = (l.tela, faixa(l.de, l.ate), l.caixa);
            let mut v = l.antes.clone();
            v.extend(self.coisas.iter().filter(|c| self.caixa_de(&c.chave) == caixa && self.toca(c, tela, &r)).map(|c| c.chave.clone()));
            invalidar(self.telas[tela].hwnd, Some(&uniao(&era, &r)));
            self.trocar_escolha(v);
            return;
        }
        if let Some(a) = self.arrasto.as_ref().filter(|a| a.andou) {
            let (antes, agora) = (a.ate, POINT { x: p.0 + self.telas[t].r.left, y: p.1 + self.telas[t].r.top });
            self.repintar_fantasmas(antes);
            if let Some(a) = &mut self.arrasto {
                a.ate = agora;
            }
            self.repintar_fantasmas(agora);
        }
        let sobre = self.em(t, p);
        if sobre != self.sobre {
            let era = std::mem::replace(&mut self.sobre, sobre);
            self.repintar_estes(era.iter().chain(&self.sobre));
        }
    }

    /// Onde os arrastados aparecem com o cursor aqui, em todas as telas.
    fn repintar_fantasmas(&self, ate: POINT) {
        let Some(a) = &self.arrasto else { return };
        let (dx, dy) = (ate.x - a.de.x, ate.y - a.de.y);
        for (tq, q) in self.escolhidas().into_iter().filter_map(|c| self.quadro_de(c)) {
            let de = self.telas[tq].r;
            for t in &self.telas {
                let (x, y) = (de.left + dx - t.r.left, de.top + dy - t.r.top);
                invalidar(t.hwnd, Some(&RECT { left: q.left + x, top: q.top + y, right: q.right + x, bottom: q.bottom + y }));
            }
        }
    }

    /// Soltou os arrastados neste ponto da área toda: em quem, ou em que casas?
    fn soltar_em(&mut self, p: POINT) -> Option<acoes::Pedido> {
        let a = self.arrasto.take()?;
        self.repintar_tudo();
        let t = self.telas.iter().position(|t| unsafe { PtInRect(&t.r, p) }.as_bool())?;
        let aqui = (p.x - self.telas[t].r.left, p.y - self.telas[t].r.top);
        // Numa pasta ou na Lixeira, vai para dentro dela.
        let alvo = self.em(t, aqui).filter(|c| !self.escolhidos.contains(c)).and_then(|c| self.coisa(&c).cloned());
        if let Some(alvo) = alvo.filter(|c| c.pasta || c.especial == Some(LIXEIRA)) {
            let itens = self.arquivos_escolhidos();
            let na_lixeira = alvo.especial.is_some();
            return (!itens.is_empty()).then(|| acoes::Pedido { fazer: if na_lixeira { Fazer::Lixeira } else { Fazer::Mover }, itens, para: if na_lixeira { PathBuf::new() } else { alvo.caminho }, nome: OsString::new() });
        }
        let mover = |itens: Vec<PathBuf>, para: PathBuf| (!itens.is_empty()).then(|| acoes::Pedido { fazer: Fazer::Mover, itens, para, nome: OsString::new() });
        // Os da pasta de uma caixa mudam de lugar no disco ao sair dela; os da área, não.
        let (de_fora, da_area) = (self.de_fora(), self.da_area_mesmo());
        if let Some(id) = self.caixa_em(t, aqui) {
            if let Some(pasta) = self.pasta_da(id) {
                let chave = motor::chave_de(&pasta);
                let itens = self.arquivos_escolhidos().into_iter().filter(|c| c.parent().map(motor::chave_de).as_ref() != Some(&chave)).collect();
                return mover(itens, pasta);
            }
            self.por_na_caixa(id, &da_area, Some(aqui));
            if !de_fora.is_empty() {
                self.cx.perto = Some((id, Instant::now() + Duration::from_secs(3600)));
            }
            return mover(de_fora, da_pessoa(self)?);
        }
        let quadro = self.quadro(&a.chave);
        if !de_fora.is_empty() || da_area.iter().any(|c| self.caixa_de(c).is_some()) {
            // Para a grade, a partir da casa em que se soltou.
            let (c, l) = self.grades[t].casa_em(aqui.0 as f32, aqui.1 as f32);
            let casa = Casa { tela: t, c, l };
            self.tirar_das_caixas(&da_area);
            let para: Vec<(String, Casa)> = da_area.into_iter().map(|c| (c, casa)).collect();
            motor::mover(&mut self.onde, &self.grades, &mut self.guardado, &para);
            self.guardar();
            self.pedir_icones();
            if !de_fora.is_empty() {
                (self.perto, self.cx.perto) = (Some((casa, Instant::now() + Duration::from_secs(3600))), None);
            }
            return mover(de_fora, da_pessoa(self)?);
        }
        let (tq, q) = quadro?;
        let de = self.telas[tq].r;
        // Todos andam o que andou o que se pegou, contado do meio da casa.
        let g = &self.grades[t];
        let casa = g.casa_em((de.left + q.left + p.x - a.de.x - self.telas[t].r.left) as f32 + g.celula.0 / 2., (de.top + q.top + p.y - a.de.y - self.telas[t].r.top) as f32 + g.celula.1 / 2.);
        let era = *self.onde.get(&a.chave)?;
        let para: Vec<(String, Casa)> = self
            .escolhidas()
            .into_iter()
            .filter_map(|c| {
                let o = self.onde.get(&c.chave)?;
                let anda = |v: u16, de: u16, para: u16, n: u16| (v as i32 - de as i32 + para as i32).clamp(0, n.max(1) as i32 - 1) as u16;
                Some((c.chave.clone(), Casa { tela: t, c: anda(o.c, era.c, casa.0, g.colunas), l: anda(o.l, era.l, casa.1, g.linhas) }))
            })
            .collect();
        motor::mover(&mut self.onde, &self.grades, &mut self.guardado, &para);
        self.guardar();
        None
    }

    /// O botão subiu. Devolve o que mandar fazer.
    pub(super) fn subiu(&mut self, t: usize, p: (i32, i32)) -> Option<acoes::Pedido> {
        if self.mexendo() {
            self.soltar_caixa();
            return None;
        }
        if let Some(l) = self.laco.take() {
            invalidar(self.telas[l.tela].hwnd, Some(&faixa(l.de, l.ate)));
        }
        let a = self.arrasto.as_ref()?;
        if a.andou {
            return self.soltar_em(POINT { x: p.0 + self.telas[t].r.left, y: p.1 + self.telas[t].r.top });
        }
        let (so_este, chave) = (a.so_este, a.chave.clone());
        self.arrasto = None;
        if so_este {
            self.escolher(&chave, false, false);
        }
        None
    }

    fn largar(&mut self) {
        if self.largar_caixa() || self.laco.take().is_some() || self.arrasto.take().is_some() {
            self.repintar_tudo();
        }
    }
}

unsafe fn tecla(h: HWND, k: VIRTUAL_KEY, repetida: bool) -> bool {
    let (ctrl, shift) = (apertada(VK_CONTROL), apertada(VK_SHIFT));
    let andar = |dx, dy| {
        com(|a| a.andar(dx, dy, ctrl, shift));
        // Aberta, a espiada segue o foco.
        espiar::seguir();
    };
    match k {
        VK_ESCAPE if espiar::aberta() => espiar::fechar(),
        // No meio de um nome digitado, o espaço é do nome.
        VK_SPACE if !ctrl && com(|a| a.digitado.0.is_empty() || a.digitado.1.elapsed() > Duration::from_millis(900)) == Some(true) => {
            if !repetida {
                com(|a| a.digitado.0.clear());
                espiar::alternar();
            }
        }
        VK_LEFT => andar(-1, 0),
        VK_RIGHT => andar(1, 0),
        VK_UP => andar(0, -1),
        VK_DOWN => andar(0, 1),
        VK_HOME | VK_END => {
            com(|a| {
                if let Some(c) = if k == VK_HOME { a.primeiro() } else { a.ultimo() }.map(|i| a.coisas[i].chave.clone()) {
                    a.ir_a(c, ctrl, shift);
                }
            });
        }
        VK_RETURN if !repetida => {
            espiar::fechar();
            abrir_escolhidos(None);
        }
        VK_F2 if !repetida => editar(),
        VK_F5 if !repetida => atualizar(),
        VK_DELETE if !repetida && !shift => lixeira(),
        VK_ESCAPE => {
            com(|a| {
                a.largar();
                a.trocar_escolha(HashSet::new());
                a.focar(None, false);
                let antes = std::mem::take(&mut a.recortados.0);
                a.repintar_estes(&antes);
            });
            let _ = ReleaseCapture();
        }
        VK_SPACE if ctrl => {
            com(|a| {
                if let Some(f) = a.foco.clone() {
                    a.escolher(&f, true, false);
                }
            });
        }
        VK_A if ctrl => todos(),
        VK_C if ctrl => copiar(h, false),
        VK_X if ctrl => copiar(h, true),
        VK_V if ctrl && !repetida => colar(h, None),
        VK_N if ctrl && shift && !repetida => nova_pasta(None),
        _ => return false,
    }
    true
}

unsafe extern "system" fn das_telas(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            com(|a| {
                if let Some(t) = a.tela_de(h) {
                    a.pintar(t, p.rcPaint, |f, x, y, alto| {
                        let _ = GdiFlush();
                        let _ = BitBlt(dc, x, y, f.w, alto, f.dc, 0, 0, SRCCOPY);
                    });
                }
            });
            let _ = EndPaint(h, &p);
            return LRESULT(0);
        }
        // ATRÁS DE TODAS, seja quem for que a mande para a frente: um clique dá a ela o teclado, e não o alto.
        WM_WINDOWPOSCHANGING if !ERGUENDO.get() => {
            let p = &mut *(lp.0 as *mut WINDOWPOS);
            // Recusar, e não trocar por HWND_BOTTOM: quem a sobe ativando (BringWindowToTop) passaria assim mesmo.
            p.flags |= SWP_NOZORDER;
            return LRESULT(0);
        }
        WM_HOTKEY => {
            crate::barra_console::atalho_da_frente(h, wp.0);
            return LRESULT(0);
        }
        // O Alt+F4 não fecha a área de trabalho.
        WM_CLOSE => return LRESULT(0),
        WM_SETCURSOR if lp.0 & 0xffff == HTCLIENT as isize => {
            // As setas de esticar, na beira de uma caixa.
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let _ = ScreenToClient(h, &mut p);
            let qual = com(|a| a.parte_em(a.tela_de(h)?, (p.x, p.y)).map(|x| x.1)).flatten();
            if let Some(caixas::Parte::Beira(dx, dy)) = qual {
                let c = match (dx, dy) {
                    (_, 0) => IDC_SIZEWE,
                    (0, _) => IDC_SIZENS,
                    (a, b) if a == b => IDC_SIZENWSE,
                    _ => IDC_SIZENESW,
                };
                SetCursor(LoadCursorW(None, c).unwrap_or_default());
                return LRESULT(1);
            }
        }
        WM_MOUSEWHEEL => {
            // O lugar vem na tela, e a roda pode ser de outro monitor que não o do foco.
            let (x, y) = ponto(lp);
            let quanto = (wp.0 >> 16) as u16 as i16 as i32;
            com(|a| {
                let t = a.telas.iter().position(|t| PtInRect(&t.r, POINT { x, y }).as_bool())?;
                let r = a.telas[t].r;
                Some(a.rodar(t, (x - r.left, y - r.top), quanto))
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            acabar_edicao(true);
            espiar::fechar();
            let (ctrl, shift) = (wp.0 & 8 != 0, wp.0 & 4 != 0);
            com(|a| a.tela_de(h).map(|t| a.desceu(t, ponto(lp), ctrl, shift)));
            SetCapture(h);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let p = ponto(lp);
            let sai = com(|a| {
                let t = a.tela_de(h)?;
                let na_tela = POINT { x: p.0 + a.telas[t].r.left, y: p.1 + a.telas[t].r.top };
                let d = a.arrasto.as_mut()?;
                let longe = (na_tela.x - d.de.x).abs() > GetSystemMetrics(SM_CXDRAG) || (na_tela.y - d.de.y).abs() > GetSystemMetrics(SM_CYDRAG);
                if d.andou || !longe {
                    return None;
                }
                d.andou = true;
                Some(a.arquivos_escolhidos())
            });
            if let Some(Some(itens)) = sai {
                if !itens.is_empty() && soltar::levar(h, &itens) {
                    com(Area::largar);
                    let _ = ReleaseCapture();
                    return LRESULT(0);
                }
            }
            com(|a| a.tela_de(h).map(|t| a.moveu(t, p)));
            let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut aviso);
            return LRESULT(0);
        }
        // `WM_MOUSELEAVE`.
        0x02A3 => {
            com(|a| {
                let era = a.sobre.take();
                a.repintar_estes(&era);
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let p = ponto(lp);
            // Com "um clique abre", o clique parado num ícone é o abrir.
            let abre = com(|a| a.um_clique && a.arrasto.as_ref().is_some_and(|d| !d.andou) && wp.0 & 12 == 0) == Some(true);
            let feito = com(|a| a.tela_de(h).and_then(|t| a.subiu(t, p))).flatten();
            let _ = ReleaseCapture();
            if let Some(p) = feito {
                pedir(p);
            }
            if abre {
                abrir_escolhidos(None);
            }
            return LRESULT(0);
        }
        // Outro programa tomou o mouse no meio.
        WM_CAPTURECHANGED if !soltar::levando() => {
            com(Area::largar);
        }
        WM_LBUTTONDBLCLK => {
            let p = ponto(lp);
            let em = com(|a| {
                let t = a.tela_de(h)?;
                let Some(c) = a.em(t, p) else {
                    // No título, enrola a caixa; no vazio, todas somem ou voltam.
                    a.largar();
                    match a.parte_em(t, p) {
                        Some((id, caixas::Parte::Titulo)) => a.abrir_ou_fechar(id),
                        Some(_) => {}
                        None => drop(a.ver_ou_esconder()),
                    }
                    return None;
                };
                a.trocar_escolha(HashSet::from([c]));
                Some(())
            });
            if em.flatten().is_some() && com(|a| a.um_clique) == Some(false) {
                abrir_escolhidos(None);
            }
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            acabar_edicao(true);
            let p = ponto(lp);
            com(|a| {
                let t = a.tela_de(h)?;
                a.largar();
                match a.em(t, p) {
                    Some(c) if a.escolhidos.contains(&c) => a.focar(Some(c), false),
                    Some(c) => {
                        a.escolher(&c, false, false);
                        a.focar(Some(c), false);
                    }
                    None => {
                        a.trocar_escolha(HashSet::new());
                        a.focar(None, false);
                    }
                }
                Some(())
            });
            return LRESULT(0);
        }
        WM_CONTEXTMENU => {
            let (x, y) = ponto(lp);
            let mut onde = POINT { x, y };
            let mut quem = h;
            if lp.0 as i32 == -1 {
                // Pela tecla: no ícone em foco, ou no canto da tela.
                if let Some((j, p)) = com(|a| {
                    let (t, r) = a.foco.as_ref().and_then(|f| a.quadro(f)).or_else(|| a.tela_de(h).map(|t| (t, RECT { right: 80, bottom: 80, ..Default::default() })))?;
                    let o = a.telas[t].r;
                    Some((a.telas[t].hwnd, POINT { x: o.left + (r.left + r.right) / 2, y: o.top + (r.top + r.bottom) / 2 }))
                }).flatten() {
                    (quem, onde) = (j, p);
                }
            }
            menu(quem, onde);
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let (k, repetida) = (VIRTUAL_KEY(wp.0 as u16), lp.0 >> 30 & 1 == 1);
            if m == WM_SYSKEYDOWN {
                if k == VK_RETURN && !repetida {
                    ver_propriedades();
                    return LRESULT(0);
                }
            } else if tecla(h, k, repetida) {
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            let c = char::from_u32(wp.0 as u32).filter(|c| !c.is_control() && !apertada(VK_CONTROL));
            // O espaço só conta no meio de um nome.
            if let Some(c) = c {
                com(|a| (c != ' ' || !a.digitado.0.is_empty()).then(|| a.procurar(c)));
            }
            return LRESULT(0);
        }
        WM_COMMAND if (wp.0 >> 16) as u32 == EN_KILLFOCUS => {
            // Depois de o Windows acabar de trocar o foco: a caixa se destrói aqui.
            let _ = PostMessageW(h, FEZ, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        FEZ => {
            if com(|a| a.edicao.as_ref().is_some_and(|e| GetFocus() != e.h)) == Some(true) {
                acabar_edicao(true);
            }
            return LRESULT(0);
        }
        // Mudar só a escala não avisa mais ninguém.
        WM_DPICHANGED => {
            SetTimer(HWND(MESTRA.load(Ordering::Acquire) as *mut _), RELOGIO_TELAS, 200, None);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
pub(super) unsafe fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ate {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
