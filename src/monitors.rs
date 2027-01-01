//! A tela do console: qual monitor é dela, e como manter jogos nele.
//!
//! A IDENTIDADE É O CAMINHO DO MONITOR (`monitorDevicePath` do DisplayConfig),
//! não `\\.\DISPLAY1`: o número GDI muda quando uma tela é ligada ou desligada,
//! e a escolha da pessoa iria parar no monitor errado. O caminho junta o
//! monitor e a saída de vídeo, e sobrevive a reinícios e a religar o cabo.
//!
//! POR QUE TORNAR A TELA PRINCIPAL DO WINDOWS: um jogo em tela cheia exclusiva
//! escolhe a saída sozinho, quase sempre a principal, e janela nenhuma pode
//! ser movida depois disso. Ser a principal é o único jeito documentado de
//! garantir onde esses jogos abrem. As janelas sem borda e com borda, que podem
//! ser movidas, são levadas para cá quando aparecem na outra tela.
use windows::{
    core::PCWSTR,
    Win32::{
        Devices::Display::*,
        Foundation::*,
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::*,
    },
};

/// Um monitor ligado agora.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// Identidade estável (caminho do monitor). Vazia se o driver não informa.
    pub id: String,
    /// "Odyssey G60SD"; o nome GDI quando o monitor não tem nome.
    pub name: String,
    /// `\\.\DISPLAY1`: só para falar com o GDI agora, nunca para guardar.
    pub gdi: String,
    /// Área do monitor em pixels físicos (o processo é DPI por monitor).
    pub rect: RECT,
    pub hz: u32,
    pub primary: bool,
    /// O Windows já viu esta tela, mas não a enxerga agora (desligada no botão, em
    /// repouso profundo, cabo solto). Só aparece nas Configurações, para a pessoa
    /// saber dela: não dá para ligar nem usar daqui.
    pub ausente: bool,
    /// As outras telas que mostram a MESMA imagem (Win+P, "Duplicar"): o Windows faz delas um
    /// monitor só, e a escolhida para o console pode ser qualquer uma.
    pub iguais: Vec<String>,
}

impl Monitor {
    /// Esta entrada é a tela `id` (ou a mostra duplicada)?
    pub fn e_a(&self, id: &str) -> bool {
        !id.is_empty() && (self.id.eq_ignore_ascii_case(id) || self.iguais.iter().any(|i| i.eq_ignore_ascii_case(id)))
    }
    pub fn width(&self) -> i32 {
        self.rect.right - self.rect.left
    }
    pub fn height(&self) -> i32 {
        self.rect.bottom - self.rect.top
    }
    /// "2560 × 1440 · 144 Hz".
    pub fn mode_label(&self) -> String {
        if self.hz > 1 {
            format!("{} × {} · {} Hz", self.width(), self.height(), self.hz)
        } else {
            format!("{} × {}", self.width(), self.height())
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn narrow(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Nome amigável e caminho de cada saída ativa, por nome GDI.
fn display_config_names() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    unsafe {
        /* A TELA QUE LIGA ENTRE AS DUAS CHAMADAS (o tamanho e a leitura) dá
         * `ERROR_INSUFFICIENT_BUFFER`, e é exatamente quando esta lista é lida: sem
         * repetir, as telas voltavam com o nome GDI no lugar do caminho e a tela
         * escolhida "sumia" por uma leitura. */
        let mut lido = None;
        for _ in 0..4 {
            let (mut paths, mut modes) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != ERROR_SUCCESS {
                return out;
            }
            let mut path_info = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode_info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let result = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path_info.as_mut_ptr(), &mut modes, mode_info.as_mut_ptr(), None);
            if result == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if result != ERROR_SUCCESS {
                return out;
            }
            path_info.truncate(paths as usize);
            lido = Some(path_info);
            break;
        }
        let Some(path_info) = lido else { return out };
        for path in &path_info {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                continue;
            }
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
                continue;
            }
            out.push((
                narrow(&source.viewGdiDeviceName),
                narrow(&target.monitorFriendlyDeviceName),
                narrow(&target.monitorDevicePath),
            ));
        }
    }
    out
}

/// O nome, o caminho e os caminhos das duplicadas de um monitor do Windows. Com "Duplicar",
/// duas telas dividem o mesmo nome GDI: só a primeira aparecia, e a outra (a TV escolhida para
/// o console, às vezes) era dada como desligada.
fn juntar_iguais<'a>(alvos: impl Iterator<Item = (&'a str, &'a str)>) -> (String, String, Vec<String>) {
    let (mut nome, mut id, mut iguais) = (String::new(), String::new(), Vec::new());
    for (i, (n, p)) in alvos.enumerate() {
        if i == 0 {
            (nome, id) = (n.to_string(), p.to_string());
            continue;
        }
        if !n.is_empty() {
            if !nome.is_empty() { nome.push_str(" + "); }
            nome.push_str(n);
        }
        if !p.is_empty() { iguais.push(p.to_string()); }
    }
    (nome, id, iguais)
}

/// "SAM75CB": fabricante e modelo, do caminho do monitor (`\\?\DISPLAY#SAM75CB#…`) ou da
/// instância (`DISPLAY\SAM75CB\…`). O "Monitor Não PnP Genérico" não tem.
pub fn modelo_de(id: &str) -> Option<&str> {
    let mut partes = id.split(['#', '\\']);
    partes.find(|p| p.eq_ignore_ascii_case("DISPLAY"))?;
    let modelo = partes.next()?;
    let b = modelo.as_bytes();
    (b.len() == 7 && b[..3].iter().all(u8::is_ascii_alphabetic) && b[3..].iter().all(u8::is_ascii_hexdigit)).then_some(modelo)
}

/// O NÚMERO DE SÉRIE DA TELA, que ela mesma diz (o EDID) e o Windows guarda até com ela desligada. O caminho
/// muda ao trocar de porta; este não. `None`: a tela não tem um que sirva.
/// A leitura do EDID segue a do DeskBox (GPL-3.0, Tianyu Zhu), em `MonitorHardwareIdentity.cs`.
pub fn serie_de(id: &str) -> Option<String> {
    use std::collections::HashMap;
    // O EDID de um caminho não muda, e quem pergunta pode ser o desenho, a cada quadro.
    static LIDAS: std::sync::Mutex<Option<HashMap<String, Option<String>>>> = std::sync::Mutex::new(None);
    let mut lidas = LIDAS.lock().unwrap_or_else(|e| e.into_inner());
    lidas.get_or_insert_with(HashMap::new).entry(id.to_string()).or_insert_with(|| serie_do_edid(&edid_de(id)?)).clone()
}

fn edid_de(id: &str) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::*;
    modelo_de(id)?;
    let partes: Vec<&str> = id.split('#').collect();
    if partes.len() != 4 || partes[1].is_empty() || partes[2].is_empty() || partes[1..3].iter().any(|p| p.contains(['\\', '/'])) {
        return None;
    }
    let chave = wide(&format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{}\{}\Device Parameters", partes[1], partes[2]));
    let mut b = vec![0u8; 1024];
    let mut n = b.len() as u32;
    let nome = wide("EDID");
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, windows::core::PCWSTR(chave.as_ptr()), windows::core::PCWSTR(nome.as_ptr()), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    r.is_ok().then(|| {
        b.truncate(n as usize);
        b
    })
}

/// O fabricante, o modelo e o número de série de um EDID inteiro.
fn serie_do_edid(edid: &[u8]) -> Option<String> {
    let bloco = edid.get(..128)?;
    let certo = bloco.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0]) && (bloco[8] | bloco[9]) != 0 && bloco.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0;
    if !certo {
        return None;
    }
    let n = u32::from_le_bytes(bloco[12..16].try_into().ok()?);
    let mut serie = (n != 0 && n != u32::MAX).then(|| format!("{n:08X}"));
    // O número escrito, num dos quatro quadros do fim. Zeros ou lixo não separam uma tela da outra.
    for quadro in bloco[54..126].chunks_exact(18).filter(|q| q.starts_with(&[0, 0, 0, 0xff, 0])) {
        let texto: String = quadro[5..].iter().map(|b| *b as char).collect();
        let texto = texto.trim_matches(['\0', ' ', '\n', '\r']);
        if texto.chars().any(|c| c.is_ascii_alphanumeric() && c != '0') && texto.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            serie = Some(format!("{}/{texto}", serie.unwrap_or_default()));
            break;
        }
    }
    serie.map(|s| format!("{:02X}{:02X}{:02X}{:02X}:{s}", bloco[8], bloco[9], bloco[10], bloco[11]))
}

/// Qual destas é a tela guardada como `id`, agora com outro caminho: a do mesmo número de série, ou a única do
/// mesmo modelo que ninguém mais guarda (`livre`), se uma das duas não diz o número.
pub fn a_mesma(id: &str, ligadas: &[(&str, bool)], serie: impl Fn(&str) -> Option<String>) -> Option<usize> {
    let unica = |serve: &dyn Fn(usize) -> bool| {
        let mut v = (0..ligadas.len()).filter(|i| serve(*i));
        v.next().filter(|_| v.next().is_none())
    };
    let dela = serie(id);
    if dela.is_some() {
        if let Some(i) = unica(&|i| serie(ligadas[i].0) == dela) {
            return Some(i);
        }
    }
    let modelo = modelo_de(id)?;
    unica(&|i| ligadas[i].1 && modelo_de(ligadas[i].0).is_some_and(|m| m.eq_ignore_ascii_case(modelo)) && (dela.is_none() || serie(ligadas[i].0).is_none()))
}

/// Os monitores ligados, o principal primeiro.
pub fn list() -> Vec<Monitor> {
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let found = &mut *(data.0 as *mut Vec<(RECT, String, bool)>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            found.push((info.monitorInfo.rcMonitor, narrow(&info.szDevice), info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0));
        }
        BOOL(1)
    }
    let mut found: Vec<(RECT, String, bool)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(visit), LPARAM(&mut found as *mut _ as isize));
    }
    let names = display_config_names();
    let mut monitors: Vec<Monitor> = found
        .into_iter()
        .map(|(rect, gdi, primary)| {
            let (name, id, iguais) = juntar_iguais(names.iter().filter(|(g, _, _)| g.eq_ignore_ascii_case(&gdi)).map(|(_, n, p)| (n.as_str(), p.as_str())));
            let hz = unsafe {
                let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
                let device = wide(&gdi);
                if EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                    dm.dmDisplayFrequency
                } else {
                    0
                }
            };
            Monitor {
                name: if name.is_empty() { gdi.trim_start_matches("\\\\.\\").to_string() } else { name },
                id: if id.is_empty() { gdi.clone() } else { id },
                gdi,
                rect,
                hz,
                primary,
                ausente: false,
                iguais,
            }
        })
        .collect();
    monitors.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    monitors
}

/// O monitor escolhido, se estiver ligado; senão o principal.
///
/// MONITOR DESLIGADO NÃO É ERRO: a TV da sala desligada não pode impedir a
/// Vitrine de abrir. Ela abre na principal e volta para a TV quando a TV voltar
/// (a escolha continua gravada).
pub fn chosen(monitors: &[Monitor], id: &str) -> Option<Monitor> {
    index_of(monitors, id).map(|i| monitors[i].clone())
}

/// A posição do monitor do console na lista (a mesma regra de `chosen`), sem
/// copiar nada: o desenho das Configurações chama isto a cada quadro.
pub fn index_of(monitors: &[Monitor], id: &str) -> Option<usize> {
    escolhida(monitors, id)
        .or_else(|| monitors.iter().position(|m| m.primary))
        .or(if monitors.is_empty() { None } else { Some(0) })
}

/// A tela escolhida, só se for ela mesma (sem cair na principal).
///
/// TROCADA DE ENTRADA, É A MESMA TV: o caminho junta o monitor e a saída de vídeo, então ligar
/// a TV em outra porta da placa (ou reinstalar o driver) muda a identidade, e a escolha caía na
/// principal sem dizer nada. Sem o caminho exato, vale a única tela ligada do mesmo modelo.
/// Duas iguais não se adivinham.
pub fn escolhida(monitors: &[Monitor], id: &str) -> Option<usize> {
    monitors.iter().position(|m| m.e_a(id)).or_else(|| {
        // Entre duas do mesmo modelo, o número de série diz qual.
        if let Some(s) = serie_de(id) {
            if let Some(i) = monitors.iter().position(|m| !m.ausente && std::iter::once(&m.id).chain(&m.iguais).any(|i| serie_de(i).as_ref() == Some(&s))) {
                return Some(i);
            }
        }
        let modelo = modelo_de(id)?;
        let mut do_modelo = (0..monitors.len()).filter(|&i| {
            let m = &monitors[i];
            !m.ausente && std::iter::once(&m.id).chain(&m.iguais).any(|i| modelo_de(i).is_some_and(|x| x.eq_ignore_ascii_case(modelo)))
        });
        do_modelo.next().filter(|_| do_modelo.next().is_none())
    })
}

/// O que fazer com a janela da Tungsten quando as telas mudam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acerto {
    Nada,
    /// Do mesmo tamanho, em outro lugar: só anda.
    Andar,
    /// De outro tamanho: o swap chain e as fontes são do antigo, reabre na tela certa.
    Reiniciar,
    /// Precisa reabrir (ou não dá para medir), mas não agora: quem chama tenta de novo.
    Depois,
}

/// Há quanto tempo a tela tem de estar do outro tamanho para valer a pena reabrir nela.
pub fn paciencia(na_frente: bool) -> std::time::Duration {
    std::time::Duration::from_millis(if na_frente { 1000 } else { 10_000 })
}

/// `medida`: o retângulo da janela vale (minimizada, ele é o do ícone). `ocupada`: há um jogo
/// aberto ou a Tungsten está escondida, e reabrir agora a poria por cima do que a pessoa usa.
pub fn acerto(janela: RECT, tela: RECT, medida: bool, ocupada: bool) -> Acerto {
    if !medida {
        return Acerto::Depois;
    }
    if janela == tela {
        return Acerto::Nada;
    }
    if (janela.right - janela.left, janela.bottom - janela.top) == (tela.right - tela.left, tela.bottom - tela.top) {
        return Acerto::Andar;
    }
    if ocupada { Acerto::Depois } else { Acerto::Reiniciar }
}

/// O monitor onde a janela está (o de maior interseção).
pub unsafe fn of_window(hwnd: HWND) -> HMONITOR {
    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
}

pub fn rect_of_id(monitor: isize) -> Option<RECT> {
    unsafe { rect_of(HMONITOR(monitor as *mut _)) }
}

pub unsafe fn rect_of(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(monitor, &mut info).as_bool().then_some(info.rcMonitor)
}

/// A janela cobre o monitor inteiro (tela cheia exclusiva ou sem bordas)?
///
/// A ÁREA CLIENTE TAMBÉM TEM DE COBRIR. Uma janela MAXIMIZADA COM BORDA num
/// monitor sem barra de tarefas passa do monitor nos quatro lados (a borda
/// fica para fora), e só pelo retângulo da janela ela parecia tela cheia: o
/// jogo ficava com a barra de título, o launcher maximizado era tratado como
/// jogo e a janela comum não era trazida nem apresentada. A barra de título
/// está DENTRO do monitor, então a área cliente não o cobre. Um jogo que põe a
/// borda para fora de propósito (cliente = monitor) continua contando.
pub fn covers(window: RECT, client: Option<RECT>, monitor: RECT) -> bool {
    let over = |r: RECT| r.left <= monitor.left && r.top <= monitor.top && r.right >= monitor.right && r.bottom >= monitor.bottom;
    over(window) && client.is_none_or(over)
}

/// A área cliente em coordenadas de tela. `None` se o Windows não informa.
pub unsafe fn client_on_screen(hwnd: HWND) -> Option<RECT> {
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).ok()?;
    let mut origin = POINT::default();
    if !ClientToScreen(hwnd, &mut origin).as_bool() {
        return None;
    }
    Some(RECT { left: origin.x, top: origin.y, right: origin.x + client.right, bottom: origin.y + client.bottom })
}

/// Torna `target` a tela principal do Windows, mantendo o arranjo: todas as
/// telas andam pelo mesmo deslocamento, e a escolhida cai em (0, 0) — que é o
/// que define a principal. É o "Tornar esta minha tela principal" das
/// Configurações do Windows, gravado no banco de configurações de vídeo.
///
/// O ARRANJO INTEIRO NUMA CHAMADA SÓ (`SetDisplayConfig`). A primeira versão
/// movia tela por tela com `ChangeDisplaySettingsEx`, começando pela principal
/// atual — e o Windows recusa tirar a principal de (0, 0) enquanto ela ainda é
/// a principal (DISP_CHANGE_FAILED). Nada mudava, nem a TV.
pub fn make_primary(target: &Monitor) -> Result<(), String> {
    set_primary(target, false)
}

/// O mesmo pedido, só validado (`SDC_VALIDATE`): nenhuma tela muda.
pub fn validate_primary(target: &Monitor) -> Result<(), String> {
    set_primary(target, true)
}

fn set_primary(target: &Monitor, validate_only: bool) -> Result<(), String> {
    if target.primary {
        return Ok(());
    }
    let (dx, dy) = (target.rect.left, target.rect.top);
    por_em(&|(x, y)| (x - dx, y - dy), validate_only).map_err(|e| match e {
        Some(n) => format!("O Windows recusou tornar {} a tela principal (código {n})", target.name),
        None => "Não foi possível ler o arranjo das telas".into(),
    })
}

/// O arranjo de agora com o canto de cada tela trocado por `novo`, numa chamada só. `Err(None)`: não deu
/// para ler; `Err(Some(n))`: o Windows recusou.
fn por_em(novo: &dyn Fn((i32, i32)) -> (i32, i32), validate_only: bool) -> Result<(), Option<i32>> {
    unsafe {
        // A tela que liga entre o tamanho e a leitura (ver `display_config_names`): repete.
        let mut lido = None;
        for _ in 0..4 {
            let (mut path_count, mut mode_count) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
                break;
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None);
            if r == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if r == ERROR_SUCCESS {
                paths.truncate(path_count as usize);
                modes.truncate(mode_count as usize);
                lido = Some((paths, modes));
            }
            break;
        }
        let Some((paths, mut modes)) = lido else { return Err(None) };
        for mode in modes.iter_mut() {
            if mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                let p = &mut mode.Anonymous.sourceMode.position;
                (p.x, p.y) = novo((p.x, p.y));
            }
        }
        let flags = if validate_only {
            SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG
        } else {
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE | SDC_ALLOW_CHANGES
        };
        match SetDisplayConfig(Some(&paths), Some(&modes), flags) {
            0 => Ok(()),
            n => Err(Some(n)),
        }
    }
}

/// De que lado das outras uma tela fica.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Lado {
    Esquerda,
    Direita,
    Cima,
    Baixo,
}

#[allow(dead_code)]
impl Lado {
    pub const TODOS: [Lado; 4] = [Lado::Esquerda, Lado::Cima, Lado::Direita, Lado::Baixo];
    pub fn nome(self) -> &'static str {
        match self {
            Lado::Esquerda => "À esquerda",
            Lado::Direita => "À direita",
            Lado::Cima => "Em cima",
            Lado::Baixo => "Embaixo",
        }
    }
}

/// O lado em que a tela `i` está; `None` quando ela fica entre as outras (ou é a única).
#[allow(dead_code)]
pub fn lado_de(telas: &[RECT], i: usize) -> Option<Lado> {
    let r = *telas.get(i)?;
    let outras = || telas.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| r);
    if telas.len() < 2 {
        None
    } else if outras().all(|o| r.left >= o.right) {
        Some(Lado::Direita)
    } else if outras().all(|o| r.right <= o.left) {
        Some(Lado::Esquerda)
    } else if outras().all(|o| r.bottom <= o.top) {
        Some(Lado::Cima)
    } else if outras().all(|o| r.top >= o.bottom) {
        Some(Lado::Baixo)
    } else {
        None
    }
}

/// O arranjo com a tela `i` encostada neste lado das outras, alinhada com a que está na ponta: assim as duas
/// se tocam por uma beira inteira, e o mouse passa. A do canto 0,0 (a principal) continua nele.
#[allow(dead_code)]
pub fn ao_lado(telas: &[RECT], i: usize, lado: Lado) -> Vec<RECT> {
    let mut v = telas.to_vec();
    let outras = telas.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| *r);
    let ponta = match lado {
        Lado::Esquerda => outras.min_by_key(|r| (r.left, r.top)),
        Lado::Direita => outras.min_by_key(|r| (-r.right, r.top)),
        Lado::Cima => outras.min_by_key(|r| (r.top, r.left)),
        Lado::Baixo => outras.min_by_key(|r| (-r.bottom, r.left)),
    };
    let (Some(o), Some(&r)) = (ponta, telas.get(i)) else { return v };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (x, y) = match lado {
        Lado::Esquerda => (o.left - w, o.top),
        Lado::Direita => (o.right, o.top),
        Lado::Cima => (o.left, o.top - h),
        Lado::Baixo => (o.left, o.bottom),
    };
    v[i] = RECT { left: x, top: y, right: x + w, bottom: y + h };
    if let Some(p) = telas.iter().position(|r| r.left == 0 && r.top == 0) {
        let (dx, dy) = (v[p].left, v[p].top);
        for r in &mut v {
            *r = RECT { left: r.left - dx, top: r.top - dy, right: r.right - dx, bottom: r.bottom - dy };
        }
    }
    v
}

/// Põe a tela `id` neste lado das outras.
#[allow(dead_code)]
pub fn posicionar(id: &str, lado: Lado, validate_only: bool) -> Result<(), String> {
    let telas = list();
    let i = telas.iter().position(|m| m.e_a(id)).ok_or("Essa tela não está mais ligada")?;
    if telas.len() < 2 {
        return Err("É a única tela ligada".into());
    }
    let antes: Vec<RECT> = telas.iter().map(|m| m.rect).collect();
    let depois = ao_lado(&antes, i, lado);
    let novo = |p: (i32, i32)| antes.iter().position(|r| (r.left, r.top) == p).map_or(p, |j| (depois[j].left, depois[j].top));
    por_em(&novo, validate_only).map_err(|e| match e {
        Some(n) => format!("O Windows recusou essa posição (código {n})"),
        None => "Não foi possível ler o arranjo das telas".into(),
    })
}

/// Onde uma janela deve ficar ao mudar de `from` para `to`.
///
/// Sem borda cobrindo a tela de origem (o "tela cheia sem bordas" dos jogos):
/// cobre a tela nova inteira. Janela comum: mesmo tamanho (cortado à tela
/// nova), na mesma posição relativa.
pub fn moved_rect(window: RECT, from: RECT, to: RECT) -> RECT {
    let (fw, fh) = (from.right - from.left, from.bottom - from.top);
    let (tw, th) = (to.right - to.left, to.bottom - to.top);
    let covers = window.left <= from.left && window.top <= from.top && window.right >= from.right && window.bottom >= from.bottom;
    if covers || fw <= 0 || fh <= 0 {
        return to;
    }
    let w = (window.right - window.left).min(tw);
    let h = (window.bottom - window.top).min(th);
    let rx = (window.left - from.left).clamp(0, (fw - (window.right - window.left)).max(0));
    let ry = (window.top - from.top).clamp(0, (fh - (window.bottom - window.top)).max(0));
    // Mesma proporção do espaço livre na tela nova.
    let fx = if fw - (window.right - window.left) > 0 { rx as f32 / (fw - (window.right - window.left)) as f32 } else { 0.5 };
    let fy = if fh - (window.bottom - window.top) > 0 { ry as f32 / (fh - (window.bottom - window.top)) as f32 } else { 0.5 };
    let left = to.left + ((tw - w) as f32 * fx).round() as i32;
    let top = to.top + ((th - h) as f32 * fy).round() as i32;
    RECT { left, top, right: left + w, bottom: top + h }
}

/// Leva a janela de outro processo para o monitor `to`, sem esperar por ela:
/// um jogo travado não pode travar a Vitrine (`SWP_ASYNCWINDOWPOS`).
/// Devolve se moveu.
pub unsafe fn move_into(hwnd: HWND, to: HMONITOR) -> bool {
    let from = of_window(hwnd);
    if from == to {
        return false;
    }
    let (Some(from_rect), Some(to_rect)) = (rect_of(from), rect_of(to)) else { return false };
    let mut window = RECT::default();
    if GetWindowRect(hwnd, &mut window).is_err() {
        return false;
    }
    /* JANELA QUE COBRE A TELA INTEIRA NÃO ANDA. É um jogo em tela cheia, e
     * quando a janela nasce não dá para saber se é exclusiva: movê-la de saída
     * de vídeo derrubou o Shadow of the Tomb Raider (tela cheia exclusiva no
     * monitor 0). Jogos em tela cheia abrem na tela principal do Windows —
     * por isso "Jogos sempre nesta tela" mantém a tela do console como a
     * principal. Só janelas comuns são trazidas. */
    if covers(window, client_on_screen(hwnd), from_rect) {
        return false;
    }
    if IsZoomed(hwnd).as_bool() {
        return levar_maximizada(hwnd, from_rect, to_rect);
    }
    let r = moved_rect(window, from_rect, to_rect);
    SetWindowPos(
        hwnd,
        HWND::default(),
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
    )
    .is_ok()
}

/// Leva uma janela MAXIMIZADA da tela `de` para a `para`, sem esperar por ela.
///
/// NUM PEDIDO SÓ (`SetWindowPlacement`): restaurar, mover e maximizar em três pedidos soltos
/// deixava a janela restaurada quando outro evento chegava no meio, e o tamanho "normal" dela
/// virava o da tela inteira (era medido ainda maximizada).
pub unsafe fn levar_maximizada(hwnd: HWND, de: RECT, para: RECT) -> bool {
    let mut lugar = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if GetWindowPlacement(hwnd, &mut lugar).is_err() {
        return false;
    }
    lugar.rcNormalPosition = normal_em(lugar.rcNormalPosition, de, para);
    lugar.showCmd = SW_SHOWMAXIMIZED.0 as u32;
    lugar.flags = WPF_ASYNCWINDOWPLACEMENT;
    SetWindowPlacement(hwnd, &lugar).is_ok()
}

/// O tamanho "normal" de uma maximizada, na tela nova: o mesmo (cortado a ela) e à mesma
/// distância do canto. A janela restaurada depois também nasce na outra tela.
fn normal_em(n: RECT, de: RECT, para: RECT) -> RECT {
    let (w, h) = ((n.right - n.left).min(para.right - para.left), (n.bottom - n.top).min(para.bottom - para.top));
    let x = para.left + (n.left - de.left).clamp(0, (para.right - para.left - w).max(0));
    let y = para.top + (n.top - de.top).clamp(0, (para.bottom - para.top - h).max(0));
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// O que aconteceu ao levar a janela do jogo para outra tela.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levar {
    /// Já estava na tela pedida.
    JaEsta,
    /// Foi levada (o pedido é assíncrono: um jogo travado não trava a Vitrine).
    Levada,
    /// Tela cheia que não dá para mover com segurança agora.
    Presa,
    Falhou,
}

/// Onde fica, na tela nova, uma janela que cobre a de origem: cobrindo a nova,
/// com a mesma sobra de cada lado (a borda que o jogo pôs para fora da tela).
pub fn covering_rect(window: RECT, from: RECT, to: RECT) -> RECT {
    RECT {
        left: to.left + (window.left - from.left),
        top: to.top + (window.top - from.top),
        right: to.right + (window.right - from.right),
        bottom: to.bottom + (window.bottom - from.bottom),
    }
}

/// O monitor que contém o retângulo (o da tela do console, pela lista).
pub unsafe fn monitor_of_rect(rect: RECT) -> HMONITOR {
    MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
}

/// Leva a janela do JOGO para a tela `to`.
///
/// TELA CHEIA SÓ ANDA QUANDO DÁ PARA SABER QUE É SEM BORDAS. Mover de saída de
/// vídeo um jogo em tela cheia exclusiva derrubou o Shadow of the Tomb Raider
/// (ver `move_into`). Sem o foco, o DXGI minimiza o jogo em tela cheia exclusiva
/// (ou o jogo põe a janela num ponto fora da tela): esse fica, `Presa`. Cobrindo
/// a tela, visível e SEM o foco, ela só pode ser sem bordas: anda e cobre a tela
/// nova. Na frente e cobrindo a tela não há como distinguir: também fica.
/// Janela comum anda como em `move_into`.
pub unsafe fn levar_jogo(hwnd: HWND, to: HMONITOR) -> Levar {
    let from = of_window(hwnd);
    if from == to {
        return Levar::JaEsta;
    }
    let (Some(from_rect), Some(to_rect)) = (rect_of(from), rect_of(to)) else { return Levar::Falhou };
    let mut window = RECT::default();
    if GetWindowRect(hwnd, &mut window).is_err() {
        return Levar::Falhou;
    }
    if IsIconic(hwnd).as_bool() || window.right <= window.left || window.bottom <= window.top {
        return Levar::Presa;
    }
    if covers(window, client_on_screen(hwnd), from_rect) {
        if GetAncestor(GetForegroundWindow(), GA_ROOT) == hwnd {
            return Levar::Presa;
        }
        let r = covering_rect(window, from_rect, to_rect);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        return if SetWindowPos(hwnd, HWND::default(), r.left, r.top, r.right - r.left, r.bottom - r.top, flags).is_ok() {
            Levar::Levada
        } else {
            Levar::Falhou
        };
    }
    if move_into(hwnd, to) { Levar::Levada } else { Levar::Falhou }
}

/// A janela está encoberta pelo Windows (DWM "cloaked"): existe, tem o foco às vezes, mas
/// ninguém a vê. A Pesquisa e o Iniciar fechados ficam assim, e a Pesquisa chega a ficar com
/// a frente depois de fechar: tratada como janela por cima, ela deixava o controle mudo.
pub unsafe fn encoberta(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let mut valor = 0u32;
    !hwnd.0.is_null() && DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut valor as *mut _ as *mut _, 4).is_ok() && valor != 0
}

/// A janela é da área de trabalho ou da barra de tarefas (de qualquer tela)?
pub unsafe fn is_shell(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
    matches!(
        String::from_utf16_lossy(&class[..n]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "matrix-area"
    )
}

/// O monitor do cursor, quando não é o do console: alguém usando a outra tela com o mouse.
pub unsafe fn cursor_elsewhere(dashboard: HWND) -> Option<HMONITOR> {
    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor).ok()?;
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
    (monitor != of_window(dashboard)).then_some(monitor)
}

/// A janela em primeiro plano está na tela do console?
///
/// A área de trabalho cobre TODAS as telas, então para ela vale a tela sob o
/// cursor: clicar na área de trabalho da outra tela é usar a outra tela.
pub unsafe fn on_console_screen(foreground: HWND, dashboard: HWND) -> bool {
    let console = of_window(dashboard);
    if is_shell(foreground) {
        let mut cursor = POINT::default();
        if GetCursorPos(&mut cursor).is_ok() {
            return MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) == console;
        }
        return true;
    }
    of_window(foreground) == console
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn a_tela_encosta_do_lado_pedido_e_a_principal_fica_no_canto() {
        let r = |x: i32, y: i32, w: i32, h: i32| RECT { left: x, top: y, right: x + w, bottom: y + h };
        let toca = |a: RECT, b: RECT| {
            let (x, y) = (a.right.min(b.right) - a.left.max(b.left), a.bottom.min(b.bottom) - a.top.max(b.top));
            (x == 0 && y > 0) || (y == 0 && x > 0)
        };
        let arranjos = [
            vec![r(0, 0, 3840, 2160), r(3840, 0, 1920, 1080)],
            vec![r(0, 0, 2560, 1440), r(-1080, -300, 1080, 1920), r(2560, 200, 1920, 1080)],
        ];
        for telas in &arranjos {
            for i in 0..telas.len() {
                for lado in Lado::TODOS {
                    let v = ao_lado(telas, i, lado);
                    assert_eq!(lado_de(&v, i), Some(lado), "{telas:?} {i} {lado:?}");
                    assert_eq!((v[0].left, v[0].top), (0, 0), "a principal saiu do canto");
                    assert!((0..v.len()).any(|j| j != i && toca(v[i], v[j])), "não encosta em ninguém: {v:?}");
                    for (a, b) in telas.iter().zip(&v) {
                        assert_eq!((a.right - a.left, a.bottom - a.top), (b.right - b.left, b.bottom - b.top));
                    }
                }
            }
        }
        assert_eq!(lado_de(&arranjos[1], 0), None, "a do meio não está de lado nenhum");
        assert_eq!(lado_de(&[r(0, 0, 10, 10)], 0), None);
        assert_eq!(ao_lado(&[r(0, 0, 10, 10)], 0, Lado::Cima), [r(0, 0, 10, 10)]);
    }

    #[test]
    fn duplicadas_sao_uma_tela_so_e_qualquer_uma_e_a_escolhida() {
        let (nome, id, iguais) = juntar_iguais([("Odyssey", "mesa"), ("S90F", "tv")].into_iter());
        assert_eq!((nome.as_str(), id.as_str(), iguais.as_slice()), ("Odyssey + S90F", "mesa", &["tv".to_string()][..]));
        assert_eq!(juntar_iguais([("S90F", "tv")].into_iter()), ("S90F".into(), "tv".into(), vec![]));
        assert_eq!(juntar_iguais(std::iter::empty()), (String::new(), String::new(), vec![]));
        let telas = [
            Monitor { id: "outra".into(), primary: true, ..Default::default() },
            Monitor { id, iguais, ..Default::default() },
        ];
        assert_eq!(index_of(&telas, "TV"), Some(1), "a duplicada não cai na principal");
        assert!(!telas[0].e_a(""));
    }

    #[test]
    fn a_tv_em_outra_porta_continua_escolhida_mas_duas_iguais_nao() {
        let tela = |id: &str, primary: bool| Monitor { id: id.into(), primary, ..Default::default() };
        let gravada = r"\\?\DISPLAY#SAM78B7#5&31df0dc&0&UID4352#{e6}";
        let mesa = tela(r"\\?\DISPLAY#SAM75CB#5&31df0dc&0&UID4353#{e6}", true);
        let nova = tela(r"\\?\DISPLAY#SAM78B7#5&31df0dc&0&UID4355#{e6}", false);
        assert_eq!(escolhida(&[mesa.clone(), nova.clone()], gravada), Some(1));
        assert_eq!(escolhida(&[mesa.clone()], gravada), None, "ausente: não é nenhuma");
        assert_eq!(index_of(&[mesa.clone()], gravada), Some(0), "e o console vai para a principal");
        let outra = tela(r"\\?\DISPLAY#SAM78B7#5&31df0dc&0&UID4356#{e6}", false);
        assert_eq!(escolhida(&[mesa.clone(), nova.clone(), outra], gravada), None, "duas do mesmo modelo");
        assert_eq!(escolhida(&[mesa, nova, tela(gravada, false)], gravada), Some(2), "a exata ganha");
        assert_eq!(escolhida(&[tela(r"\\.\DISPLAY1", true)], r"\\.\DISPLAY2"), None);
    }

    #[test]
    fn o_numero_de_serie_acha_a_tela_em_outra_porta() {
        let edid = |n: u32, texto: &str| {
            let mut b = vec![0u8; 128];
            b[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
            b[8..12].copy_from_slice(&[0x4c, 0x2d, 0xb7, 0x78]);
            b[12..16].copy_from_slice(&n.to_le_bytes());
            b[54..59].copy_from_slice(&[0, 0, 0, 0xff, 0]);
            b[59..72].fill(b' ');
            b[59..59 + texto.len()].copy_from_slice(texto.as_bytes());
            b[127] = b[..127].iter().fold(0u8, |a, x| a.wrapping_sub(*x));
            b
        };
        assert_eq!(serie_do_edid(&edid(7, "H4ZT5\n")).as_deref(), Some("4C2DB778:00000007/H4ZT5"));
        assert_eq!(serie_do_edid(&edid(7, "0000")).as_deref(), Some("4C2DB778:00000007"));
        assert_eq!(serie_do_edid(&edid(0, "")), None, "sem número nenhum");
        let mut torto = edid(7, "A");
        torto[127] ^= 1;
        assert!(serie_do_edid(&torto).is_none() && serie_do_edid(&torto[..90]).is_none());

        let id = |uid: u32| format!(r"\\?\DISPLAY#SAM78B7#5&31df0dc&0&UID{uid}#{{e6}}");
        let (velha, um, dois) = (id(1), id(2), id(3));
        let series = |s: &str| if s == velha || s == dois { Some("x".to_string()) } else { Some("y".into()) };
        // Duas do mesmo modelo: o número separa, mesmo com a certa já em uso.
        assert_eq!(a_mesma(&velha, &[(&um, true), (&dois, false)], series), Some(1));
        assert_eq!(a_mesma(&velha, &[(&um, true)], series), None, "a do lado é outra tela");
        let nada = |_: &str| None;
        assert_eq!(a_mesma(&velha, &[(&um, true)], nada), Some(0), "sem número, a única do modelo");
        assert_eq!(a_mesma(&velha, &[(&um, false)], nada), None, "mas não a que já é de outra");
        assert_eq!(a_mesma(&velha, &[(&um, true), (&dois, true)], nada), None);
        assert_eq!(a_mesma("tela0", &[("tela1", true)], nada), None);
    }

    #[test]
    fn a_janela_do_tungsten_acompanha_a_troca_de_telas() {
        let (tv, mesa) = (r(0, 0, 3840, 2160), r(0, 0, 1920, 1080));
        assert_eq!(acerto(tv, tv, true, false), Acerto::Nada);
        assert_eq!(acerto(mesa, r(3840, 0, 5760, 1080), true, true), Acerto::Andar, "do mesmo tamanho anda até com jogo");
        assert_eq!(acerto(tv, mesa, true, false), Acerto::Reiniciar);
        assert_eq!(acerto(tv, mesa, true, true), Acerto::Depois, "com jogo ou escondida, fica para depois");
        assert_eq!(acerto(r(-32000, -32000, -31840, -31972), tv, false, false), Acerto::Depois, "minimizada não reabre à toa");
    }

    #[test]
    fn a_maximizada_leva_o_tamanho_normal_dela() {
        let (de, para) = (r(0, 0, 1920, 1080), r(1920, 0, 5760, 2160));
        assert_eq!(normal_em(r(100, 80, 1100, 780), de, para), r(2020, 80, 3020, 780));
        // Para uma tela menor à esquerda: cortada e inteira dentro dela.
        assert_eq!(normal_em(r(2500, 900, 5500, 2100), para, r(-1280, 0, 0, 720)), r(-1280, 0, 0, 720));
    }

    #[test]
    fn janela_sem_borda_cobre_a_tela_nova_e_comum_mantem_tamanho() {
        let tv = r(-1920, 0, 0, 1080);
        let monitor = r(0, 0, 2560, 1440);
        // Sem borda ocupando a TV inteira: cobre o monitor inteiro.
        assert_eq!(moved_rect(tv, tv, monitor), monitor);
        // Janela de 1280×720 no canto da TV: mesmo tamanho, mesmo canto.
        assert_eq!(moved_rect(r(-1920, 0, -640, 720), tv, monitor), r(0, 0, 1280, 720));
        // Centralizada na TV: centralizada no monitor.
        assert_eq!(moved_rect(r(-1600, 180, -320, 900), tv, monitor), r(640, 360, 1920, 1080));
        // Maior que a tela nova: cortada a ela.
        assert_eq!(moved_rect(r(0, 0, 3840, 2160), r(0, 0, 3840, 2160), r(3840, 0, 5760, 1080)), r(3840, 0, 5760, 1080));
    }

    #[test]
    fn tela_cheia_levada_cobre_a_tela_nova_com_a_mesma_sobra() {
        let tv = r(-1920, 0, 0, 1080);
        let monitor = r(0, 0, 2560, 1440);
        // Sem bordas, exatamente a tela: exatamente a tela nova.
        assert_eq!(covering_rect(monitor, monitor, tv), tv);
        // Com a borda posta para fora (8 px dos lados, 31 em cima): a mesma sobra na nova.
        assert_eq!(covering_rect(r(-8, -31, 2568, 1448), monitor, tv), r(-1928, -31, 8, 1088));
    }

    #[test]
    fn maximizada_com_borda_nao_e_tela_cheia() {
        let tela = r(0, 0, 3840, 2160);
        // Tela cheia sem bordas e exclusiva: janela e cliente são o monitor.
        assert!(covers(tela, Some(tela), tela));
        // Borda posta para fora de propósito: o cliente é o monitor.
        assert!(covers(r(-8, -31, 3848, 2168), Some(tela), tela));
        // Maximizada num monitor sem barra de tarefas: a janela passa dos quatro
        // lados, mas a barra de título está dentro da tela.
        assert!(!covers(r(-11, -11, 3851, 2171), Some(r(0, 34, 3840, 2160)), tela));
        // Com barra de tarefas nem a janela cobre.
        assert!(!covers(r(-11, -11, 3851, 2099), Some(r(0, 34, 3840, 2088)), tela));
        // Sem a área cliente, vale a janela (o que valia antes).
        assert!(covers(tela, None, tela));
    }

    #[test]
    fn escolha_ausente_cai_na_principal() {
        let a = Monitor { id: "A".into(), primary: false, ..Default::default() };
        let b = Monitor { id: "B".into(), primary: true, ..Default::default() };
        let all = vec![b.clone(), a.clone()];
        assert_eq!(chosen(&all, "a").map(|m| m.id), Some("A".into()));
        assert_eq!(chosen(&all, "desligado").map(|m| m.id), Some("B".into()));
        assert_eq!(chosen(&all, "").map(|m| m.id), Some("B".into()));
        assert!(chosen(&[], "A").is_none());
    }

    #[test]
    fn lista_os_monitores_ligados() {
        let monitors = list();
        assert!(!monitors.is_empty(), "nenhum monitor ligado");
        assert!(monitors[0].primary, "a principal vem primeiro");
        assert!(monitors.iter().all(|m| m.width() > 0 && m.height() > 0 && !m.id.is_empty()));
    }
}
