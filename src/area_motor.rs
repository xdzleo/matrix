//! O MOTOR DA ÁREA DE TRABALHO: o que há nela, onde cada ícone fica e o que a pessoa escolheu no Windows.
//! Nada aqui desenha.
//!
//! A LISTA é a das duas pastas (a da pessoa e a de todos) mais os lugares do Windows que ela deixou à vista
//! (Lixeira, Este Computador...).
//!
//! A POSIÇÃO de cada um é uma casa da grade de um monitor, num arquivo nosso: as do Explorer não são lidas nem
//! mexidas. Um monitor desligado, ou uma resolução menor, empresta outra casa ao ícone sem gravar: quando a
//! tela volta, ele volta para onde estava.
use crate::arquivos_motor::{self as motor, Dados, Ordem};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use windows::core::{w, GUID, HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;

/// Um lugar do Windows que pode ficar na área de trabalho.
pub struct Especial {
    pub clsid: &'static str,
    /// O nome, se o Windows não disser o dele.
    pub nome: &'static str,
    pub abre: &'static str,
    /// Aparece quando a pessoa nunca escolheu.
    padrao: bool,
}
pub const LIXEIRA: usize = 1;
pub const ESPECIAIS: [Especial; 5] = [
    Especial { clsid: "{20D04FE0-3AEA-1069-A2D8-08002B30309D}", nome: "Este Computador", abre: "shell:MyComputerFolder", padrao: false },
    Especial { clsid: "{645FF040-5081-101B-9F08-00AA002F954E}", nome: "Lixeira", abre: "shell:RecycleBinFolder", padrao: true },
    Especial { clsid: "{59031A47-3F72-44A7-89C5-5595FE6B30EE}", nome: "Pasta da pessoa", abre: "shell:UsersFilesFolder", padrao: false },
    Especial { clsid: "{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", nome: "Rede", abre: "shell:NetworkPlacesFolder", padrao: false },
    Especial { clsid: "{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}", nome: "Painel de Controle", abre: "shell:ControlPanelFolder", padrao: false },
];

/// O que a pessoa escolheu no Windows sobre a área de trabalho.
#[derive(Clone, Debug, PartialEq)]
pub struct Escolhas {
    pub especiais: [bool; 5],
    /// "Mostrar ícones da área de trabalho" desligado.
    pub sem_icones: bool,
    pub ocultos: bool,
    pub do_sistema: bool,
    pub sem_extensao: bool,
    /// O lado do ícone, em unidades de tela a 100%.
    pub icone: u32,
}

const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";

pub fn numero(raiz: HKEY, chave: &str, nome: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(raiz, &HSTRING::from(chave), &HSTRING::from(nome), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) }.is_ok().then_some(v)
}

impl Escolhas {
    pub fn ler() -> Escolhas {
        let no = |chave: &str, nome: &str| numero(HKEY_CURRENT_USER, &format!(r"{EXPLORER}\{chave}"), nome);
        Escolhas {
            especiais: std::array::from_fn(|i| no(r"HideDesktopIcons\NewStartPanel", ESPECIAIS[i].clsid).map_or(ESPECIAIS[i].padrao, |v| v == 0)),
            sem_icones: no("Advanced", "HideIcons") == Some(1),
            ocultos: no("Advanced", "Hidden") == Some(1),
            do_sistema: no("Advanced", "ShowSuperHidden") == Some(1),
            sem_extensao: no("Advanced", "HideFileExt") != Some(0),
            icone: numero(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\Shell\Bags\1\Desktop", "IconSize").unwrap_or(48).clamp(16, 256),
        }
    }
}

/// Um ícone da área de trabalho.
#[derive(Clone, Debug, PartialEq)]
pub struct Coisa {
    /// Quem ele é, para a posição: o caminho em minúsculas, ou `::{...}` de um lugar do Windows.
    pub chave: String,
    pub nome: String,
    pub caminho: PathBuf,
    pub ext: String,
    pub pasta: bool,
    pub fraco: bool,
    pub na_nuvem: bool,
    pub data: i64,
    /// Qual dos `ESPECIAIS`.
    pub especial: Option<usize>,
}

pub fn chave_de(caminho: &Path) -> String {
    caminho.to_string_lossy().to_lowercase()
}

fn conhecida(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// A pasta da pessoa, que recebe o que se cria e se cola, e a de todos.
pub fn pastas() -> Vec<PathBuf> {
    [FOLDERID_Desktop, FOLDERID_PublicDesktop].iter().filter_map(conhecida).collect()
}

/// O nome que o Windows dá a um dos especiais, que a pessoa pode ter mudado.
fn nome_do_especial(i: usize) -> String {
    unsafe {
        let nome = || -> windows::core::Result<String> {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("::{}", ESPECIAIS[i].clsid)), None)?;
            let p = item.GetDisplayName(SIGDN_NORMALDISPLAY)?;
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            Ok(s)
        };
        nome().ok().filter(|s| !s.is_empty()).unwrap_or_else(|| ESPECIAIS[i].nome.into())
    }
}

/// O Windows conhece esta extensão? Só as conhecidas ele esconde.
fn conhecido(ext: &str) -> bool {
    let mut k = HKEY::default();
    unsafe {
        let ha = RegOpenKeyExW(HKEY_CLASSES_ROOT, &HSTRING::from(format!(".{ext}")), 0, KEY_READ, &mut k).is_ok();
        if ha {
            let _ = RegCloseKey(k);
        }
        ha
    }
}

/// O nome como aparece embaixo do ícone.
fn nome_a_vista(nome: &str, pasta: bool, sem_extensao: bool, conhecido: &mut impl FnMut(&str) -> bool) -> String {
    let Some((antes, ext)) = nome.rsplit_once('.').filter(|(a, _)| !pasta && !a.is_empty()) else { return nome.into() };
    let ext = ext.to_lowercase();
    // A do atalho nunca aparece, como no Explorer.
    if matches!(ext.as_str(), "lnk" | "url" | "pif") || sem_extensao && conhecido(&ext) { antes.into() } else { nome.into() }
}

/// Junta o que se leu das pastas com os lugares do Windows, na ordem em que os novos ganham casa.
pub fn montar(lidas: &[(PathBuf, Dados)], e: &Escolhas, nome_especial: impl Fn(usize) -> String, mut conhecido: impl FnMut(&str) -> bool) -> Vec<Coisa> {
    let mut v: Vec<Coisa> = (0..ESPECIAIS.len())
        .filter(|i| e.especiais[*i])
        .map(|i| Coisa { chave: format!("::{}", ESPECIAIS[i].clsid.to_lowercase()), nome: nome_especial(i), caminho: ESPECIAIS[i].abre.into(), ext: String::new(), pasta: false, fraco: false, na_nuvem: false, data: 0, especial: Some(i) })
        .collect();
    // Num bloco só, para a ordem ser a mesma da janela dos arquivos.
    let (mut todos, mut de) = (Dados::default(), Vec::new());
    for (pasta, d) in lidas {
        for (i, t) in d.itens.iter().enumerate() {
            const DO_SISTEMA: u32 = 4;
            let escondido = t.oculto() && !(e.ocultos && (e.do_sistema || t.atributos & DO_SISTEMA == 0));
            if !escondido {
                todos.por(d.letras(i), t.atributos, t.tamanho, t.data, 0);
                de.push((pasta, t));
            }
        }
    }
    v.extend(motor::ordenar(&todos, Ordem::Nome, false, true).into_iter().map(|n| {
        let n = n as usize;
        let (pasta, t) = de[n];
        let nome = todos.nome(n);
        let caminho = pasta.join(todos.arquivo(n));
        Coisa { chave: chave_de(&caminho), nome: nome_a_vista(&nome, t.pasta(), e.sem_extensao, &mut conhecido), ext: String::from_utf16_lossy(motor::tipo(&todos, n)).to_lowercase(), caminho, pasta: t.pasta(), fraco: t.oculto(), na_nuvem: t.na_nuvem(), data: t.data, especial: None }
    }));
    v
}

/// Lê tudo. Numa thread: a área de trabalho pode estar numa pasta da rede. `None`: a da pessoa não abriu, e o
/// que já está na tela fica.
pub fn ler_em(e: &Escolhas, pastas: Vec<PathBuf>) -> Option<Vec<Coisa>> {
    if e.sem_icones {
        return Some(Vec::new());
    }
    let mut lidas = Vec::new();
    for (i, p) in pastas.into_iter().enumerate() {
        match motor::ler(&p) {
            Ok(d) => lidas.push((p, d)),
            Err(_) if i > 0 => {}
            Err(_) => return None,
        }
    }
    let mut vistos: HashMap<String, bool> = HashMap::new();
    Some(montar(&lidas, e, nome_do_especial, |x| *vistos.entry(x.into()).or_insert_with(|| conhecido(x))))
}

/// Há algo na Lixeira?
pub fn lixeira_cheia() -> bool {
    let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut i) }.is_ok() && i.i64NumItems > 0
}

/* ---------------- a grade ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Casa {
    pub tela: usize,
    pub c: u16,
    pub l: u16,
}

/// A grade de um monitor. A origem é o canto da janela dele.
#[derive(Clone, Debug, PartialEq)]
pub struct Grade {
    pub id: String,
    pub principal: bool,
    pub colunas: u16,
    pub linhas: u16,
    pub celula: (f32, f32),
    pub origem: (f32, f32),
    pub icone: f32,
    pub k: f32,
    /// As casas embaixo de uma caixa (`area_caixas`): ícone nenhum fica nelas.
    pub tapadas: HashSet<(u16, u16)>,
}

impl Grade {
    /// `util`: a parte livre da tela, contada do canto dela. `icone`: o lado escolhido no Windows. `aperto`:
    /// 1, ou menos para caberem todos.
    pub fn nova(id: String, principal: bool, util: (f32, f32, f32, f32), k: f32, icone: u32, aperto: f32) -> Grade {
        let lado = (icone as f32 * k * aperto).round().max(16.);
        let cw = (lado + 36. * k * aperto).max(76. * k * aperto).round();
        let ch = (lado + 52. * k * aperto.max(0.7)).round();
        let folga = (6. * k).round();
        let (w, h) = ((util.2 - folga * 2.).max(cw), (util.3 - folga * 2.).max(ch));
        Grade { id, principal, colunas: (w / cw) as u16, linhas: (h / ch) as u16, celula: (cw, ch), origem: (util.0 + folga, util.1 + folga), icone: lado, k, tapadas: HashSet::new() }
    }
    pub fn cabem(&self) -> usize {
        (self.colunas as usize * self.linhas as usize).saturating_sub(self.tapadas.len())
    }
    fn livre(&self, c: u16, l: u16) -> bool {
        !self.tapadas.contains(&(c, l))
    }
    /// O canto da casa, em pixels da janela.
    pub fn canto(&self, c: u16, l: u16) -> (f32, f32) {
        (self.origem.0 + self.celula.0 * c as f32, self.origem.1 + self.celula.1 * l as f32)
    }
    /// A casa mais perto deste ponto.
    pub fn casa_em(&self, x: f32, y: f32) -> (u16, u16) {
        let em = |v: f32, o: f32, t: f32, n: u16| ((v - o) / t).floor().clamp(0., n.max(1) as f32 - 1.) as u16;
        (em(x, self.origem.0, self.celula.0, self.colunas), em(y, self.origem.1, self.celula.1, self.linhas))
    }
}

/// Onde a pessoa deixou cada um: o monitor e a casa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guardado(pub BTreeMap<String, (String, u16, u16)>);

impl Guardado {
    pub fn ler(arquivo: &Path) -> Guardado {
        let v: Option<serde_json::Value> = std::fs::metadata(arquivo).ok().filter(|m| m.len() < 8 << 20).and_then(|_| std::fs::read(arquivo).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        let mut g = Guardado::default();
        for (tela, itens) in v.as_ref().and_then(|v| v["telas"].as_object()).into_iter().flatten() {
            for (chave, casa) in itens.as_object().into_iter().flatten() {
                let n = |i: usize| casa[i].as_u64().and_then(|n| u16::try_from(n).ok());
                if let (Some(c), Some(l)) = (n(0), n(1)) {
                    g.0.insert(chave.clone(), (tela.clone(), c, l));
                }
            }
        }
        g
    }
    /// Um arquivo pela metade nunca toma o lugar do bom.
    pub fn gravar(&self, arquivo: &Path) -> std::io::Result<()> {
        let mut telas = serde_json::Map::new();
        for (chave, (tela, c, l)) in &self.0 {
            let t = telas.entry(tela.clone()).or_insert_with(|| serde_json::json!({}));
            t[chave] = serde_json::json!([c, l]);
        }
        if let Some(p) = arquivo.parent() {
            std::fs::create_dir_all(p)?;
        }
        let novo = arquivo.with_extension("json.novo");
        std::fs::write(&novo, serde_json::to_vec_pretty(&serde_json::json!({ "versao": 1, "telas": telas }))?)?;
        std::fs::rename(&novo, arquivo)
    }
    pub fn por(&mut self, chave: &str, grades: &[Grade], casa: Casa) {
        self.0.insert(chave.into(), (grades[casa.tela].id.clone(), casa.c, casa.l));
    }
    /// O ícone mudou de nome: a posição vai com ele.
    pub fn renomear(&mut self, de: &str, para: &str) {
        if let Some(c) = self.0.get(de).cloned() {
            self.0.insert(para.into(), c);
        }
    }
    /// A tela agora tem outro nome (foi para outra porta).
    pub fn trocar_tela(&mut self, de: &str, para: &str) {
        self.0.values_mut().filter(|v| v.0 == de).for_each(|v| v.0 = para.into());
    }
}

/// As casas livres, na ordem: a tela principal primeiro, de cima para baixo e depois para a direita.
fn livres<'a>(grades: &'a [Grade], ocupadas: &'a HashSet<Casa>) -> impl Iterator<Item = Casa> + 'a {
    let mut telas: Vec<usize> = (0..grades.len()).collect();
    telas.sort_by_key(|t| !grades[*t].principal);
    telas.into_iter().flat_map(move |tela| (0..grades[tela].colunas).flat_map(move |c| (0..grades[tela].linhas).map(move |l| Casa { tela, c, l }))).filter(|c| !ocupadas.contains(c) && grades[c.tela].livre(c.c, c.l))
}

/// A casa livre mais perto desta, na mesma tela se houver.
pub fn mais_perto(grades: &[Grade], ocupadas: &HashSet<Casa>, de: Casa) -> Option<Casa> {
    livres(grades, ocupadas).min_by_key(|c| {
        let d = |a: u16, b: u16| (a as i64 - b as i64).pow(2);
        (c.tela != de.tela, d(c.c, de.c) + d(c.l, de.l))
    })
}

/// A casa de cada um. Os novos vão para a primeira livre, ou para perto de `perto`, e ficam guardados ali.
/// `true`: há o que gravar.
pub fn arranjar(chaves: &[&str], grades: &[Grade], g: &mut Guardado, perto: Option<Casa>) -> (HashMap<String, Casa>, bool) {
    let (mut onde, mut ocupadas, mut mudou) = (HashMap::new(), HashSet::new(), false);
    if grades.is_empty() {
        return (onde, false);
    }
    let mut sobram = Vec::new();
    for chave in chaves {
        let casa = g.0.get(*chave).and_then(|(id, c, l)| {
            let tela = grades.iter().position(|x| x.id == *id)?;
            (*c < grades[tela].colunas && *l < grades[tela].linhas && grades[tela].livre(*c, *l)).then_some(Casa { tela, c: *c, l: *l })
        });
        match casa.filter(|c| ocupadas.insert(*c)) {
            Some(c) => drop(onde.insert(chave.to_string(), c)),
            None => sobram.push(*chave),
        }
    }
    let mut perto = perto.filter(|p| p.tela < grades.len());
    for chave in sobram {
        let novo = !g.0.contains_key(chave);
        let casa = match perto.filter(|_| novo) {
            Some(p) => mais_perto(grades, &ocupadas, p),
            None => livres(grades, &ocupadas).next(),
        };
        // Sem casa livre nenhuma, eles se empilham na última: nenhum some.
        let ultima = || {
            let tela = grades.iter().position(|x| x.principal).unwrap_or(0);
            Casa { tela, c: grades[tela].colunas.max(1) - 1, l: grades[tela].linhas.max(1) - 1 }
        };
        let c = casa.unwrap_or_else(ultima);
        ocupadas.insert(c);
        if novo && casa.is_some() {
            g.por(chave, grades, c);
            mudou = true;
            // Os próximos seguem este.
            perto = perto.map(|_| c);
        }
        onde.insert(chave.to_string(), c);
    }
    (onde, mudou)
}

/// Leva estes para as casas pedidas; quem já está nelas fica, e o que chegou vai para a livre mais perto.
pub fn mover(onde: &mut HashMap<String, Casa>, grades: &[Grade], g: &mut Guardado, para: &[(String, Casa)]) {
    let vao: HashSet<&str> = para.iter().map(|p| p.0.as_str()).collect();
    let mut ocupadas: HashSet<Casa> = onde.iter().filter(|(k, _)| !vao.contains(k.as_str())).map(|(_, c)| *c).collect();
    for (chave, casa) in para {
        let c = if ocupadas.contains(casa) || !grades[casa.tela].livre(casa.c, casa.l) { mais_perto(grades, &ocupadas, *casa).unwrap_or(*casa) } else { *casa };
        ocupadas.insert(c);
        onde.insert(chave.clone(), c);
        g.por(chave, grades, c);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrumar {
    Nome,
    Tipo,
    Data,
}

/// Os lugares do Windows e as pastas antes, como no Explorer.
pub fn em_ordem(v: &mut [&Coisa], por: Arrumar) {
    // A lista já vem pelo nome.
    v.sort_by(|a, b| {
        let antes = |c: &Coisa| (c.especial.is_none(), !c.pasta);
        antes(a).cmp(&antes(b)).then_with(|| match por {
            Arrumar::Nome => std::cmp::Ordering::Equal,
            Arrumar::Tipo => a.ext.cmp(&b.ext),
            Arrumar::Data => b.data.cmp(&a.data),
        })
    });
}

/// Põe os de cada tela em fila, nesta ordem. Ninguém muda de tela.
pub fn arrumar(coisas: &[Coisa], onde: &mut HashMap<String, Casa>, grades: &[Grade], g: &mut Guardado, por: Arrumar) {
    let mut v: Vec<&Coisa> = coisas.iter().collect();
    em_ordem(&mut v, por);
    for tela in 0..grades.len() {
        let linhas = grades[tela].linhas.max(1) as usize;
        let daqui: Vec<&&Coisa> = v.iter().filter(|c| onde.get(&c.chave).is_some_and(|o| o.tela == tela)).collect();
        let casas = (0..grades[tela].colunas as usize * linhas).map(|i| Casa { tela, c: (i / linhas) as u16, l: (i % linhas) as u16 }).filter(|c| grades[tela].livre(c.c, c.l));
        for (casa, c) in casas.zip(daqui) {
            g.por(&c.chave, grades, casa);
            onde.insert(c.chave.clone(), casa);
        }
    }
}

/// As telas com a grade no maior tamanho em que cabem `n` ícones.
pub fn que_cabem(n: usize, montar: impl Fn(f32) -> Vec<Grade>) -> Vec<Grade> {
    let mut v = Vec::new();
    for aperto in [1., 0.85, 0.7, 0.55, 0.42] {
        v = montar(aperto);
        if v.iter().map(Grade::cabem).sum::<usize>() >= n {
            break;
        }
    }
    v
}

/// O vizinho nesta direção: o mais perto, contando dobrado o que foge da linha.
pub fn vizinho(em: &[(usize, (f32, f32))], de: (f32, f32), dx: i32, dy: i32) -> Option<usize> {
    em.iter()
        .filter_map(|(i, p)| {
            let (x, y) = (p.0 - de.0, p.1 - de.1);
            let (frente, lado) = if dx != 0 { (x * dx as f32, y.abs()) } else { (y * dy as f32, x.abs()) };
            (frente > 1.).then_some((*i, frente + lado * 2.5))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|v| v.0)
}

/// Acorda `avisar` quando muda uma das escolhas da pessoa no Windows. A thread dorme até lá.
pub fn vigiar_escolhas(avisar: impl Fn() + Send + 'static) {
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Threading::*;
    let _ = std::thread::Builder::new().name("matrix-area-escolhas".into()).stack_size(128 << 10).spawn(move || unsafe {
        let nomes = [w!(r"Control Panel\Desktop"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers")];
        let mut v: Vec<(HKEY, HANDLE)> = Vec::new();
        for n in nomes {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, n, 0, KEY_NOTIFY, &mut k).is_ok() {
                if let Ok(e) = CreateEventW(None, false, false, None) {
                    v.push((k, e));
                }
            }
        }
        let armar = |(k, e): &(HKEY, HANDLE)| RegNotifyChangeKeyValue(*k, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, *e, true).is_ok();
        v.retain(armar);
        let alcas: Vec<HANDLE> = v.iter().map(|x| x.1).collect();
        while !alcas.is_empty() {
            let i = WaitForMultipleObjects(&alcas, false, INFINITE).0 as usize;
            // Armada antes do aviso: o que mudar durante a leitura avisa de novo.
            if i >= v.len() || !armar(&v[i]) {
                break;
            }
            avisar();
        }
    });
}

#[cfg(test)]
mod testes {
    use super::*;

    fn grade(id: &str, principal: bool, colunas: u16, linhas: u16) -> Grade {
        Grade { id: id.into(), principal, colunas, linhas, celula: (80., 100.), origem: (0., 0.), icone: 48., k: 1., tapadas: HashSet::new() }
    }
    fn casa(tela: usize, c: u16, l: u16) -> Casa {
        Casa { tela, c, l }
    }

    #[test]
    fn os_novos_descem_pela_principal_e_ficam_onde_estao() {
        let telas = [grade("b", false, 3, 3), grade("a", true, 2, 2)];
        let mut g = Guardado::default();
        let (o, mudou) = arranjar(&["1", "2", "3"], &telas, &mut g, None);
        assert!(mudou && o["1"] == casa(1, 0, 0) && o["2"] == casa(1, 0, 1) && o["3"] == casa(1, 1, 0));
        // O do meio sai: os outros não andam.
        let (o, mudou) = arranjar(&["1", "3"], &telas, &mut g, None);
        assert!(!mudou && o["3"] == casa(1, 1, 0));
        // E um novo enche o buraco.
        assert_eq!(arranjar(&["1", "3", "4"], &telas, &mut g, None).0["4"], casa(1, 0, 1));
    }

    #[test]
    fn a_tela_que_some_empresta_e_devolve() {
        let duas = [grade("a", true, 4, 4), grade("b", false, 4, 4)];
        let mut g = Guardado::default();
        g.0.insert("x".into(), ("b".into(), 3, 2));
        g.0.insert("y".into(), ("a".into(), 3, 3));
        let antes = g.clone();
        let (o, mudou) = arranjar(&["x", "y"], &duas[..1], &mut g, None);
        assert!(!mudou && g == antes && o["x"] == casa(0, 0, 0) && o["y"] == casa(0, 3, 3));
        // Resolução menor: o que ficou de fora entra, e o guardado é o mesmo.
        let (o, _) = arranjar(&["x", "y"], &[grade("a", true, 2, 2), grade("b", false, 2, 2)], &mut g, None);
        assert!(o["y"].c < 2 && o["x"] != o["y"] && g == antes);
        assert_eq!(arranjar(&["x", "y"], &duas, &mut g, None).0["x"], casa(1, 3, 2));
    }

    #[test]
    fn dois_na_mesma_casa_e_mais_do_que_cabe() {
        let telas = [grade("a", true, 2, 2)];
        let mut g = Guardado::default();
        g.0.insert("1".into(), ("a".into(), 1, 1));
        g.0.insert("2".into(), ("a".into(), 1, 1));
        let (o, _) = arranjar(&["1", "2"], &telas, &mut g, None);
        assert_ne!(o["1"], o["2"]);
        let nomes: Vec<String> = (0..9).map(|n| n.to_string()).collect();
        let v: Vec<&str> = nomes.iter().map(String::as_str).collect();
        let (o, _) = arranjar(&v, &telas, &mut g, None);
        assert!(o.len() == 9 && o.values().all(|c| c.c < 2 && c.l < 2), "nenhum some");
        assert!(arranjar(&v, &[], &mut g, None).0.is_empty());
    }

    #[test]
    fn colar_perto_do_cursor_e_mover_sem_sobrepor() {
        let telas = [grade("a", true, 5, 5), grade("b", false, 5, 5)];
        let mut g = Guardado::default();
        let (mut o, _) = arranjar(&["1"], &telas, &mut g, None);
        let (n, _) = arranjar(&["1", "2", "3"], &telas, &mut g, Some(casa(1, 2, 2)));
        assert_eq!(n["2"], casa(1, 2, 2));
        assert!(n["3"].tela == 1 && n["3"].c.abs_diff(2) + n["3"].l.abs_diff(2) == 1);
        o.extend(n);
        mover(&mut o, &telas, &mut g, &[("1".into(), casa(1, 2, 2))]);
        assert!(o["1"].tela == 1 && o["1"] != o["2"] && o["1"] != o["3"], "quem já estava fica");
        assert_eq!(g.0["1"].0, "b");
        // Dois trocando de lugar com eles mesmos não contam como ocupados.
        let (a, b) = (o["2"], o["3"]);
        mover(&mut o, &telas, &mut g, &[("2".into(), b), ("3".into(), a)]);
        assert!(o["2"] == b && o["3"] == a);
    }

    #[test]
    fn embaixo_de_uma_caixa_ninguem_fica() {
        let mut telas = [grade("a", true, 4, 3)];
        let mut g = Guardado::default();
        g.0.insert("x".into(), ("a".into(), 1, 1));
        let antes = g.clone();
        telas[0].tapadas = [(0, 0), (1, 0), (0, 1), (1, 1)].into();
        assert_eq!(telas[0].cabem(), 8);
        // Só emprestada: sem a caixa, ele volta.
        let (mut o, mudou) = arranjar(&["x"], &telas, &mut g, None);
        assert!(!mudou && g == antes && o["x"] == casa(0, 0, 2));
        mover(&mut o, &telas, &mut g, &[("x".into(), casa(0, 0, 0))]);
        assert!(telas[0].livre(o["x"].c, o["x"].l));
        let nomes: Vec<String> = (0..8).map(|n| n.to_string()).collect();
        let v: Vec<&str> = nomes.iter().map(String::as_str).collect();
        let (o, _) = arranjar(&v, &telas, &mut Guardado::default(), None);
        assert!(o.values().all(|c| telas[0].livre(c.c, c.l)) && o.values().collect::<HashSet<_>>().len() == 8);
        g.trocar_tela("a", "b");
        assert_eq!(g.0["x"].0, "b");
    }

    #[test]
    fn o_arquivo_das_posicoes_vai_e_volta() {
        let p = std::env::temp_dir().join(format!("matrix-area-{}", std::process::id()));
        let a = p.join("area.json");
        let mut g = Guardado::default();
        assert_eq!(Guardado::ler(&a), g);
        g.0.insert(r"c:\ç ã.txt".into(), (r"\\?\DISPLAY#1".into(), 3, 9));
        g.0.insert("::{1}".into(), ("b".into(), 0, 0));
        g.gravar(&a).unwrap();
        g.gravar(&a).unwrap();
        assert_eq!(Guardado::ler(&a), g);
        g.renomear("::{1}", "outro");
        assert_eq!(g.0["outro"].0, "b");
        for torto in ["", "{", "[]", r#"{"telas":{"a":{"x":[1],"y":"z","w":[-1,99999999]}}}"#] {
            std::fs::write(&a, torto).unwrap();
            assert_eq!(Guardado::ler(&a), Guardado::default(), "{torto}");
        }
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn a_grade_serve_em_toda_tela() {
        for (w, h) in [(1280., 720.), (1920., 1080.), (3840., 2160.), (1080., 1920.)] {
            for k in [1., 1.5, 2., 3.] {
                for icone in [16, 48, 96, 256] {
                    let g = Grade::nova("a".into(), true, (0., 0., w, h - 48. * k), k, icone, 1.);
                    assert!(g.colunas > 0 && g.linhas > 0, "{w} {k} {icone}");
                    for (c, l) in [(0, 0), (g.colunas - 1, g.linhas - 1)] {
                        let p = g.canto(c, l);
                        assert_eq!(g.casa_em(p.0 + 1., p.1 + 1.), (c, l));
                    }
                    assert_eq!(g.casa_em(-9e9, 9e9), (0, g.linhas - 1));
                }
            }
        }
        // 200 ícones numa TV em 300%: a grade se aperta até caberem.
        let v = que_cabem(200, |a| vec![Grade::nova("a".into(), true, (0., 0., 3840., 2016.), 3., 48, a)]);
        assert!(v[0].cabem() >= 200 && v[0].icone < 144., "{v:?}");
        assert_eq!(que_cabem(20, |a| vec![Grade::nova("a".into(), true, (0., 0., 3840., 2016.), 3., 48, a)])[0].icone, 144.);
    }

    #[test]
    fn a_lista_segue_as_escolhas() {
        let mut d = Dados::default();
        for (n, a) in [("b.txt", 0x20u32), ("Jogo.lnk", 0x20), ("desktop.ini", 0x26), ("segredo", 0x22), ("Pasta.v2", 0x10), ("x.zzz", 0x20)] {
            d.por(&n.encode_utf16().collect::<Vec<_>>(), a, 1, 2, 0);
        }
        let mut e = Escolhas { especiais: [true, true, false, false, false], sem_icones: false, ocultos: false, do_sistema: false, sem_extensao: true, icone: 48 };
        let ver = |e: &Escolhas| montar(&[(r"C:\A".into(), d.clone())], e, |i| ESPECIAIS[i].nome.into(), |x| x == "txt").into_iter().map(|c| c.nome).collect::<Vec<_>>();
        assert_eq!(ver(&e), ["Este Computador", "Lixeira", "Pasta.v2", "b", "Jogo", "x.zzz"]);
        (e.ocultos, e.sem_extensao, e.especiais) = (true, false, [false; 5]);
        assert_eq!(ver(&e), ["Pasta.v2", "b.txt", "Jogo", "segredo", "x.zzz"]);
        e.do_sistema = true;
        assert!(ver(&e).contains(&"desktop.ini".to_string()));
        let c = &montar(&[(r"C:\A".into(), d.clone())], &e, |_| String::new(), |_| false)[1];
        assert!(c.chave == r"c:\a\b.txt" && c.caminho == Path::new(r"C:\A\b.txt") && c.ext == "txt");
    }

    #[test]
    fn arrumar_nao_troca_ninguem_de_tela() {
        let telas = [grade("a", true, 3, 2), grade("b", false, 2, 2)];
        let c = |chave: &str, ext: &str, data: i64, pasta: bool, especial: Option<usize>| Coisa { chave: chave.into(), nome: chave.into(), caminho: chave.into(), ext: ext.into(), pasta, fraco: false, na_nuvem: false, data, especial };
        let v = [c("lixo", "", 0, false, Some(1)), c("p", "", 9, true, None), c("a", "txt", 1, false, None), c("b", "exe", 5, false, None), c("z", "txt", 7, false, None)];
        let mut g = Guardado::default();
        g.0.insert("z".into(), ("b".into(), 1, 1));
        let nomes: Vec<&str> = v.iter().map(|c| c.chave.as_str()).collect();
        let (mut onde, _) = arranjar(&nomes, &telas, &mut g, None);
        arrumar(&v, &mut onde, &telas, &mut g, Arrumar::Data);
        assert_eq!([&onde["lixo"], &onde["p"], &onde["b"], &onde["a"], &onde["z"]], [&casa(0, 0, 0), &casa(0, 0, 1), &casa(0, 1, 0), &casa(0, 1, 1), &casa(1, 0, 0)]);
        arrumar(&v, &mut onde, &telas, &mut g, Arrumar::Nome);
        assert_eq!(onde["a"], casa(0, 1, 0));
        assert_eq!(g.0["z"], ("b".into(), 0, 0));
    }

    #[test]
    fn as_setas_vao_para_o_mais_perto() {
        let em = [(0, (0., 0.)), (1, (0., 100.)), (2, (80., 0.)), (3, (400., 100.))];
        assert_eq!(vizinho(&em, (0., 0.), 1, 0), Some(2));
        assert_eq!(vizinho(&em, (0., 0.), 0, 1), Some(1));
        // Um pouco fora da linha e perto ganha do que está na linha e longe.
        assert_eq!(vizinho(&em, (0., 100.), 1, 0), Some(2));
        assert_eq!(vizinho(&em, (0., 0.), -1, 0), None);
    }

    #[test]
    fn le_as_escolhas_e_as_pastas_deste_windows() {
        let e = Escolhas::ler();
        assert!((16..=256).contains(&e.icone));
        assert!(!pastas().is_empty());
        let _ = lixeira_cheia();
    }
}
