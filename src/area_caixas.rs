//! AS CAIXAS DA ÁREA DE TRABALHO: um pedaço da grade com nome, que junta ícones ou mostra uma pasta.
//!
//! NENHUM ARQUIVO SAI DO LUGAR por causa delas. Na caixa de ícones soltos eles continuam na área de trabalho, e a
//! caixa só guarda quais são; desfeita, cada um volta para a casa que tinha. A caixa de uma pasta mostra o que há
//! nela, e o que se arrasta para dentro vai para a pasta, como numa janela de arquivos.
//!
//! O TAMANHO É EM CASAS da grade: ela sempre encaixa, e nenhum ícone fica metade embaixo dela. Um monitor
//! desligado ou uma resolução menor empresta outro lugar à caixa, sem gravar.
//!
//! PARADA NÃO FAZ NADA, como o resto da área: quem acorda uma caixa é o aviso da pasta dela. Cada pasta é lida
//! numa thread só dela: uma da rede que não responde não segura a área nem as outras caixas.
//!
//! A ideia das caixas com a pasta de verdade dentro é a do DeskBox (GPL-3.0, Tianyu Zhu); o código é daqui.
use super::*;

/// O título, a margem e a beira que estica, em unidades a 100%.
const TITULO: f32 = 30.;
const MARGEM: f32 = 3.;
const DENTRO: f32 = 4.;
const BEIRA: f32 = 6.;
/// Uma pasta enorme não enche a memória de nomes: o resto se vê na janela de arquivos.
const QUANTOS: usize = 1000;
/// Uma pasta que não abriu é tentada de novo depois disto.
const DE_NOVO_MS: u32 = 60_000;
const JUNTA_MS: u32 = 150;

#[derive(Clone, Debug, PartialEq)]
pub enum Dentro {
    /// As chaves dos ícones, na ordem. As que não existem agora ficam: o arquivo pode voltar.
    Soltos(Vec<String>),
    Pasta(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caixa {
    pub id: u32,
    pub nome: String,
    pub tela: String,
    pub c: u16,
    pub l: u16,
    pub w: u16,
    pub h: u16,
    /// Só o título à vista.
    pub fechada: bool,
    pub dentro: Dentro,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caixas {
    pub v: Vec<Caixa>,
    pub escondidas: bool,
}

/// Onde uma caixa está agora, em casas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lugar {
    pub id: u32,
    pub tela: usize,
    pub c: u16,
    pub l: u16,
    pub w: u16,
    pub h: u16,
    pub fechada: bool,
}

impl Lugar {
    fn cruza(&self, o: &Lugar) -> bool {
        self.tela == o.tela && self.c < o.c + o.w && o.c < self.c + self.w && self.l < o.l + o.h && o.l < self.l + self.h
    }
    pub fn casas(self) -> impl Iterator<Item = (u16, u16)> {
        (self.c..self.c + self.w).flat_map(move |c| (self.l..self.l + self.h).map(move |l| (c, l)))
    }
}

impl Caixas {
    /// O arquivo delas, ao lado do das posições.
    pub fn arquivo(posicoes: &Path) -> PathBuf {
        let nome = posicoes.file_stem().unwrap_or_default().to_string_lossy();
        posicoes.with_file_name(format!("{nome}-caixas.json"))
    }

    pub fn ler(arquivo: &Path) -> Caixas {
        let v: serde_json::Value = std::fs::metadata(arquivo).ok().filter(|m| m.len() < 8 << 20).and_then(|_| std::fs::read(arquivo).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut r = Caixas { v: Vec::new(), escondidas: v["escondidas"].as_bool().unwrap_or(false) };
        for x in v["caixas"].as_array().into_iter().flatten() {
            let n = |k: &str| x[k].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n < 4096);
            let dentro = match (x["pasta"].as_str(), x["itens"].as_array()) {
                (Some(p), _) if !p.is_empty() => Dentro::Pasta(p.into()),
                (_, Some(i)) => Dentro::Soltos(i.iter().filter_map(|s| Some(s.as_str()?.to_string())).collect()),
                _ => continue,
            };
            let (Some(id), Some(c), Some(l), Some(w), Some(h)) = (x["id"].as_u64().and_then(|i| u32::try_from(i).ok()), n("c"), n("l"), n("w"), n("h")) else { continue };
            if w == 0 || h == 0 || r.v.iter().any(|o| o.id == id) {
                continue;
            }
            r.v.push(Caixa { id, nome: x["nome"].as_str().unwrap_or("Caixa").into(), tela: x["tela"].as_str().unwrap_or_default().into(), c, l, w, h, fechada: x["fechada"].as_bool().unwrap_or(false), dentro });
        }
        r
    }

    /// Um arquivo pela metade nunca toma o lugar do bom.
    pub fn gravar(&self, arquivo: &Path) -> std::io::Result<()> {
        let uma = |x: &Caixa| {
            let mut j = serde_json::json!({ "id": x.id, "nome": x.nome, "tela": x.tela, "c": x.c, "l": x.l, "w": x.w, "h": x.h, "fechada": x.fechada });
            match &x.dentro {
                Dentro::Soltos(v) => j["itens"] = serde_json::json!(v),
                Dentro::Pasta(p) => j["pasta"] = serde_json::json!(p.to_string_lossy()),
            }
            j
        };
        if let Some(p) = arquivo.parent() {
            std::fs::create_dir_all(p)?;
        }
        let novo = arquivo.with_extension("json.novo");
        let j = serde_json::json!({ "versao": 1, "escondidas": self.escondidas, "caixas": self.v.iter().map(uma).collect::<Vec<_>>() });
        std::fs::write(&novo, serde_json::to_vec_pretty(&j)?)?;
        std::fs::rename(&novo, arquivo)
    }

    pub fn uma(&self, id: u32) -> Option<&Caixa> {
        self.v.iter().find(|x| x.id == id)
    }
    fn uma_mut(&mut self, id: u32) -> Option<&mut Caixa> {
        self.v.iter_mut().find(|x| x.id == id)
    }

    /// Tira estes de onde estiverem. `true`: algum estava numa caixa.
    fn tirar(&mut self, chaves: &[String]) -> bool {
        let mut mudou = false;
        for x in &mut self.v {
            if let Dentro::Soltos(v) = &mut x.dentro {
                let antes = v.len();
                v.retain(|c| !chaves.contains(c));
                mudou |= v.len() != antes;
            }
        }
        mudou
    }

    /// Põe estes na caixa, antes de `antes` (ou no fim).
    fn por(&mut self, id: u32, chaves: &[String], antes: Option<&str>) {
        self.tirar(chaves);
        if let Some(Caixa { dentro: Dentro::Soltos(v), .. }) = self.uma_mut(id) {
            let i = antes.and_then(|a| v.iter().position(|c| c == a)).unwrap_or(v.len());
            v.splice(i..i, chaves.iter().cloned());
        }
    }

    /// O arquivo mudou de nome: o novo entra ao lado do velho, que fica para o caso de a mudança não dar certo.
    fn renomear(&mut self, de: &str, para: &str) -> bool {
        for x in &mut self.v {
            if let Dentro::Soltos(v) = &mut x.dentro {
                if let Some(i) = v.iter().position(|c| c == de) {
                    v.retain(|c| c != para);
                    v.insert((i + 1).min(v.len()), para.into());
                    return true;
                }
            }
        }
        false
    }
}

/// O lugar de cada caixa nestas telas. Quem não cabe onde estava vai para o primeiro vão.
pub fn lugares(x: &Caixas, grades: &[Grade]) -> Vec<Lugar> {
    let mut v: Vec<Lugar> = Vec::new();
    if x.escondidas || grades.is_empty() {
        return v;
    }
    let principal = grades.iter().position(|g| g.principal).unwrap_or(0);
    for x in &x.v {
        let tela = grades.iter().position(|g| g.id == x.tela).unwrap_or(principal);
        let g = &grades[tela];
        let (w, h) = (x.w.clamp(1, g.colunas.max(1)), if x.fechada { 1 } else { x.h.clamp(1, g.linhas.max(1)) });
        let l = Lugar { id: x.id, tela, c: x.c.min(g.colunas.saturating_sub(w)), l: x.l.min(g.linhas.saturating_sub(h)), w, h, fechada: x.fechada };
        let l = if v.iter().any(|o| o.cruza(&l)) { vao(&v, grades, l).unwrap_or(l) } else { l };
        v.push(l);
    }
    v
}

/// O vão mais perto de `l`, do mesmo tamanho, na mesma tela.
fn vao(ja: &[Lugar], grades: &[Grade], l: Lugar) -> Option<Lugar> {
    let g = &grades[l.tela];
    if l.w > g.colunas || l.h > g.linhas {
        return None;
    }
    (0..=g.colunas - l.w)
        .flat_map(|c| (0..=g.linhas - l.h).map(move |y| Lugar { c, l: y, ..l }))
        .filter(|n| !ja.iter().any(|o| o.id != n.id && o.cruza(n)))
        .min_by_key(|n| (n.c as i64 - l.c as i64).pow(2) + (n.l as i64 - l.l as i64).pow(2))
}

/// O retângulo de uma caixa, na janela da tela dela.
fn quadro_do_lugar(g: &Grade, l: &Lugar) -> RECT {
    let ((x, y), m) = (g.canto(l.c, l.l), MARGEM * g.k);
    let alto = if l.fechada { TITULO * g.k } else { g.celula.1 * l.h as f32 - m * 2. };
    RECT { left: (x + m) as i32, top: (y + m) as i32, right: (x + g.celula.0 * l.w as f32 - m) as i32, bottom: (y + m + alto) as i32 }
}

/// A parte de uma caixa que está sob o cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Parte {
    Titulo,
    /// Que lados se esticam daqui: -1, 0 ou 1 em cada direção.
    Beira(i32, i32),
    Miolo,
}

fn parte(r: &RECT, k: f32, fechada: bool, p: (i32, i32)) -> Option<Parte> {
    if p.0 < r.left || p.0 >= r.right || p.1 < r.top || p.1 >= r.bottom {
        return None;
    }
    let b = (BEIRA * k) as i32;
    let lado = |v: i32, a: i32, z: i32| if v < a + b { -1 } else if v >= z - b { 1 } else { 0 };
    let (dx, dy) = (lado(p.0, r.left, r.right), if fechada { 0 } else { lado(p.1, r.top, r.bottom) });
    Some(match () {
        _ if (dx, dy) != (0, 0) => Parte::Beira(dx, dy),
        _ if (p.1 - r.top) as f32 <= TITULO * k => Parte::Titulo,
        _ => Parte::Miolo,
    })
}

/// O que se está arrastando de uma caixa.
struct Mexe {
    id: u32,
    parte: Parte,
    /// Onde o botão desceu, na área toda.
    de: POINT,
    andou: bool,
    /// Para onde ela vai se soltar agora, e se cabe ali.
    alvo: Option<(Lugar, bool)>,
}

/// O que a área guarda das caixas.
#[derive(Default)]
pub struct DasCaixas {
    pub guardadas: Caixas,
    pub lugares: Vec<Lugar>,
    /// Quanto cada uma está rolada, em pixels.
    roladas: HashMap<u32, i32>,
    /// Em que caixa cada ícone aparece, e em que posição.
    pub nas: HashMap<String, (u32, usize)>,
    quantos: HashMap<u32, usize>,
    /// O que não é da grade: o que está numa caixa e o que veio da pasta de uma.
    fora: HashSet<String>,
    de_pasta: HashSet<String>,
    /// O que se leu de cada pasta. `None`: não abriu.
    lidas: HashMap<String, Option<Vec<Coisa>>>,
    vigias: HashMap<String, Vigia>,
    lendo: HashSet<String>,
    outra_vez: HashSet<String>,
    /// Os da área mesmo, sem os das pastas.
    da_area: Vec<Coisa>,
    mexe: Option<Mexe>,
    /// A caixa em que se abriu o menu.
    pub menu: Option<u32>,
    /// A caixa que fica com o que chegar por um pedido daqui, e até quando.
    pub perto: Option<(u32, Instant)>,
}

/// As pastas que avisaram que mudaram (de outra thread).
static SUJAS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn sujar(chave: &str) {
    let mut v = SUJAS.lock().unwrap_or_else(|e| e.into_inner());
    if !v.iter().any(|c| c == chave) {
        v.push(chave.into());
    }
}

/// Espera um pouco: vários avisos seguidos da mesma pasta viram uma leitura.
pub(super) fn esperar(ms: u32) {
    let h = MESTRA.load(Ordering::Acquire);
    if h != 0 {
        unsafe { SetTimer(HWND(h as *mut _), RELOGIO_CAIXAS, ms, None) };
    }
}

impl DasCaixas {
    pub fn novas(posicoes: &Path) -> DasCaixas {
        DasCaixas { guardadas: Caixas::ler(&Caixas::arquivo(posicoes)), ..Default::default() }
    }
    /// Nas provas, sem quem ouça.
    #[cfg(test)]
    pub fn largar_vigias(&mut self) {
        self.vigias.clear();
    }
}

impl Area {
    fn guardar_caixas(&self) {
        self.mandar(Trabalho::Caixas(self.cx.guardadas.clone()));
    }

    /* ---- a pasta de cada uma ---- */

    /// Lê as pastas das caixas. `so`: só estas.
    pub(super) fn ler_caixas(&mut self, so: Option<&[String]>) {
        let v: Vec<PathBuf> = self.cx.guardadas.v.iter().filter_map(|x| if let Dentro::Pasta(p) = &x.dentro { Some(p.clone()) } else { None }).collect();
        // A pasta de uma caixa desfeita não é mais vigiada.
        let ha: HashSet<String> = v.iter().map(|p| motor::chave_de(p)).collect();
        self.cx.vigias.retain(|c, _| ha.contains(c));
        self.cx.lidas.retain(|c, _| ha.contains(c));
        for p in v {
            let chave = motor::chave_de(&p);
            if so.is_some_and(|s| !s.contains(&chave)) {
                continue;
            }
            if !self.cx.lendo.insert(chave.clone()) {
                self.cx.outra_vez.insert(chave);
                continue;
            }
            // Os lugares do Windows são da área; "mostrar ícones" também é dela.
            let e = Escolhas { especiais: [false; 5], sem_icones: false, ..self.escolhas.clone() };
            let quem = chave.clone();
            let ler = move || {
                crate::covers::init_com();
                crate::arquivos_motor::sem_perguntas();
                let v = motor::ler_em(&e, vec![p]).map(|mut v| {
                    v.truncate(QUANTOS);
                    v
                });
                entregar(Volta::Caixa(chave, v));
            };
            if std::thread::Builder::new().name("matrix-area-caixa".into()).spawn(ler).is_err() {
                self.cx.lendo.remove(&quem);
            }
        }
    }

    /// As que avisaram, e as que não abriram.
    pub(super) fn ler_caixas_sujas(&mut self) {
        let mut v = std::mem::take(&mut *SUJAS.lock().unwrap_or_else(|e| e.into_inner()));
        v.extend(self.cx.lidas.iter().filter(|(_, l)| l.is_none()).map(|l| l.0.clone()));
        self.ler_caixas(Some(&v));
    }

    pub(super) fn chegou_caixa(&mut self, chave: String, v: Option<Vec<Coisa>>) {
        self.cx.lendo.remove(&chave);
        let Some(pasta) = self.cx.guardadas.v.iter().find_map(|x| match &x.dentro {
            Dentro::Pasta(p) if motor::chave_de(p) == chave => Some(p.clone()),
            _ => None,
        }) else { return };
        if self.cx.outra_vez.remove(&chave) {
            self.ler_caixas(Some(std::slice::from_ref(&chave)));
        }
        if v.is_none() {
            self.cx.vigias.remove(&chave);
            esperar(DE_NOVO_MS);
        } else if !self.cx.vigias.contains_key(&chave) {
            let (a, b) = (chave.clone(), chave.clone());
            let dizer = move |x: Aviso| {
                sujar(&a);
                avisar(DA_CAIXA, usize::from(x == Aviso::Perdeu));
            };
            // O que mudou entre a leitura e o primeiro aviso.
            let pronto = move |_: usize, _: u64| {
                sujar(&b);
                avisar(DA_CAIXA, 0);
            };
            if let Some(v) = Vigia::novo(pasta, dizer, pronto) {
                self.cx.vigias.insert(chave.clone(), v);
            }
        }
        let mudou = self.cx.lidas.get(&chave) != Some(&v);
        self.cx.lidas.insert(chave, v);
        if mudou {
            self.recompor();
            // A que estava "abrindo" pode ter vindo vazia, e aí a lista é a mesma.
            for l in &self.cx.lugares {
                self.repintar_caixa(l.id);
            }
        }
    }

    /// Uma pasta avisou. `perdeu`: o aviso dela parou de valer.
    pub(super) fn caixa_mudou(&mut self, perdeu: bool) {
        if perdeu {
            let v = SUJAS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            self.cx.vigias.retain(|c, _| !v.contains(c));
        }
        // Uma pasta que não sabe avisar cairia e seria relida sem parar.
        esperar(if perdeu { DE_NOVO_MS } else { JUNTA_MS });
    }

    /// A lista inteira de novo, com o que se tem lido.
    fn recompor(&mut self) {
        if self.lista_lida {
            let (v, e, c) = (self.cx.da_area.clone(), self.escolhas.clone(), self.cheia);
            self.chegou_lista(Some(v), e, c);
        }
    }

    /// Junta o que há nas pastas das caixas ao que há na área.
    pub(super) fn com_as_pastas(&mut self, lista: Vec<Coisa>) -> Vec<Coisa> {
        let mut v = lista.clone();
        self.cx.da_area = lista;
        let mut ha: HashSet<String> = v.iter().map(|c| c.chave.clone()).collect();
        self.cx.de_pasta.clear();
        for c in self.cx.lidas.values().flatten().flatten() {
            if ha.insert(c.chave.clone()) {
                self.cx.de_pasta.insert(c.chave.clone());
                v.push(c.clone());
            }
        }
        v
    }

    /* ---- os lugares ---- */

    /// As telas que foram para outra porta levam os ícones e as caixas com elas.
    pub(super) fn seguir_as_telas(&mut self) {
        let usadas: HashSet<String> = self.guardado.0.values().map(|v| v.0.clone()).chain(self.cx.guardadas.v.iter().map(|x| x.tela.clone())).filter(|t| !t.is_empty()).collect();
        let ligadas: Vec<(String, bool)> = self.telas.iter().map(|t| (t.id.clone(), !usadas.contains(&t.id))).collect();
        let v: Vec<(&str, bool)> = ligadas.iter().map(|t| (t.0.as_str(), t.1)).collect();
        for velha in usadas.iter().filter(|u| !ligadas.iter().any(|t| t.0 == **u)) {
            let Some(i) = crate::monitors::a_mesma(velha, &v, crate::monitors::serie_de) else { continue };
            self.guardado.trocar_tela(velha, v[i].0);
            self.cx.guardadas.v.iter_mut().filter(|x| x.tela == *velha).for_each(|x| x.tela = v[i].0.into());
            self.guardar();
            self.guardar_caixas();
        }
    }

    /// Quem fica fora da grade: os das caixas (até das escondidas) e os das pastas delas.
    pub(super) fn separar(&mut self) {
        let mut fora = self.cx.de_pasta.clone();
        for x in &self.cx.guardadas.v {
            if let Dentro::Soltos(v) = &x.dentro {
                fora.extend(v.iter().cloned());
            }
        }
        self.cx.fora = fora;
    }
    pub(super) fn na_grade(&self, chave: &str) -> bool {
        !self.cx.fora.contains(chave)
    }

    /// Com os lugares já certos: o que aparece em cada caixa, e em que ordem.
    pub(super) fn encher_caixas(&mut self) {
        let (mut nas, mut quantos) = (HashMap::new(), HashMap::new());
        let ha: HashSet<&str> = self.cx.da_area.iter().map(|c| c.chave.as_str()).collect();
        for l in &self.cx.lugares {
            let Some(x) = self.cx.guardadas.uma(l.id) else { continue };
            let mut n = 0;
            let mut por = |chave: &str| {
                nas.entry(chave.to_string()).or_insert_with(|| {
                    n += 1;
                    (l.id, n - 1)
                });
            };
            match &x.dentro {
                Dentro::Soltos(v) => v.iter().filter(|c| ha.contains(c.as_str())).for_each(|c| por(c)),
                Dentro::Pasta(p) => self.cx.lidas.get(&motor::chave_de(p)).into_iter().flatten().flatten().filter(|c| self.cx.de_pasta.contains(&c.chave)).for_each(|c| por(&c.chave)),
            }
            quantos.insert(l.id, n);
        }
        (self.cx.nas, self.cx.quantos) = (nas, quantos);
        for l in self.cx.lugares.clone() {
            self.rolar_para(l.id, self.cx.roladas.get(&l.id).copied().unwrap_or(0));
        }
    }

    fn lugar(&self, id: u32) -> Option<&Lugar> {
        self.cx.lugares.iter().find(|l| l.id == id)
    }
    fn quadro_da_caixa(&self, l: &Lugar) -> RECT {
        quadro_do_lugar(&self.grades[l.tela], l)
    }
    /// Onde ficam os ícones dela.
    fn miolo(&self, l: &Lugar) -> RECT {
        let (r, k) = (self.quadro_da_caixa(l), self.grades[l.tela].k);
        let d = (DENTRO * k) as i32;
        RECT { left: r.left + d, top: r.top + (TITULO * k) as i32, right: r.right - d, bottom: r.bottom - d }
    }
    /// Quanto cada coluna anda dentro da caixa.
    fn passo(&self, l: &Lugar) -> i32 {
        let m = self.miolo(l);
        ((m.right - m.left) / l.w.max(1) as i32).max(1)
    }

    /// O canto do ícone na janela, se ele aparece agora.
    pub(super) fn canto_na_caixa(&self, chave: &str) -> Option<(usize, i32, i32)> {
        let (id, n) = *self.cx.nas.get(chave)?;
        let l = self.lugar(id).filter(|l| !l.fechada)?;
        let (g, m, passo) = (&self.grades[l.tela], self.miolo(l), self.passo(l));
        let alto = g.celula.1 as i32;
        let y = m.top + (n / l.w as usize) as i32 * alto - self.cx.roladas.get(&id).copied().unwrap_or(0);
        let x = m.left + (n % l.w as usize) as i32 * passo + (passo - g.celula.0 as i32) / 2;
        (y < m.bottom && y + alto > m.top).then_some((l.tela, x, y))
    }

    /// O pedaço da janela em que este ícone pode aparecer.
    pub(super) fn recorte(&self, chave: &str) -> Option<RECT> {
        let (id, _) = self.cx.nas.get(chave)?;
        Some(self.miolo(self.lugar(*id)?))
    }

    /// Aparece em algum lugar, mesmo que seja preciso rolar?
    pub(super) fn alcanca(&self, chave: &str) -> bool {
        self.onde.contains_key(chave) || self.cx.nas.contains_key(chave)
    }
    pub(super) fn caixa_de(&self, chave: &str) -> Option<u32> {
        self.cx.nas.get(chave).map(|n| n.0)
    }

    pub(super) fn parte_em(&self, t: usize, p: (i32, i32)) -> Option<(u32, Parte)> {
        self.cx.lugares.iter().filter(|l| l.tela == t).find_map(|l| Some((l.id, parte(&self.quadro_da_caixa(l), self.grades[t].k, l.fechada, p)?)))
    }
    pub(super) fn caixa_em(&self, t: usize, p: (i32, i32)) -> Option<u32> {
        self.parte_em(t, p).map(|p| p.0)
    }
    /// A pasta que a caixa mostra. `None`: os ícones dela são da área.
    pub(super) fn pasta_da(&self, id: u32) -> Option<PathBuf> {
        match &self.cx.guardadas.uma(id)?.dentro {
            Dentro::Pasta(p) => Some(p.clone()),
            Dentro::Soltos(_) => None,
        }
    }
    /// A caixa a que um pedido do menu ou do teclado se refere.
    pub(super) fn caixa_do_pedido(&self) -> Option<u32> {
        self.cx.menu.or_else(|| self.caixa_de(self.foco.as_ref()?))
    }

    /* ---- rolar ---- */

    fn rolar_para(&mut self, id: u32, y: i32) -> bool {
        let Some(l) = self.lugar(id).copied() else { return false };
        let m = self.miolo(&l);
        let linhas = self.cx.quantos.get(&id).copied().unwrap_or(0).div_ceil(l.w.max(1) as usize) as i32;
        let maior = if l.fechada { 0 } else { (linhas * self.grades[l.tela].celula.1 as i32 - (m.bottom - m.top)).max(0) };
        let y = y.clamp(0, maior);
        self.cx.roladas.insert(id, y) != Some(y)
    }

    /// A roda do mouse. `false`: não há o que rolar ali.
    pub(super) fn rodar(&mut self, t: usize, p: (i32, i32), quanto: i32) -> bool {
        let Some(id) = self.caixa_em(t, p) else { return false };
        let Some(alto) = self.lugar(id).map(|l| self.grades[l.tela].celula.1) else { return false };
        let era = self.cx.roladas.get(&id).copied().unwrap_or(0);
        if self.rolar_para(id, era - (alto * quanto as f32 / 120.) as i32) {
            self.pedir_icones();
            self.repintar_caixa(id);
        }
        true
    }

    /// Abre e rola a caixa até este ícone aparecer inteiro.
    pub(super) fn mostrar(&mut self, chave: &str) {
        let Some((id, n)) = self.cx.nas.get(chave).copied() else { return };
        if self.lugar(id).is_some_and(|l| l.fechada) {
            self.abrir_ou_fechar(id);
        }
        let Some(l) = self.lugar(id).copied() else { return };
        let (m, alto) = (self.miolo(&l), self.grades[l.tela].celula.1 as i32);
        let y = (n / l.w as usize) as i32 * alto;
        let era = self.cx.roladas.get(&id).copied().unwrap_or(0);
        if self.rolar_para(id, era.clamp((y + alto - (m.bottom - m.top)).min(y), y)) {
            self.pedir_icones();
            self.repintar_caixa(id);
        }
    }

    /// As setas dentro da caixa em que está o foco. `None`: saiu dela, ou não há foco em nenhuma.
    pub(super) fn vizinho_na_caixa(&self, dx: i32, dy: i32) -> Option<String> {
        let (id, n) = *self.cx.nas.get(self.foco.as_ref()?)?;
        let w = self.lugar(id)?.w as i32;
        let coluna = n as i32 % w + dx;
        let para = n as i32 + dx + dy * w;
        let vale = (0..w).contains(&coluna) && para >= 0;
        vale.then(|| self.cx.nas.iter().find(|(_, v)| **v == (id, para as usize)).map(|v| v.0.clone())).flatten()
    }

    /* ---- a pintura ---- */

    pub(super) fn repintar_caixa(&self, id: u32) {
        if let Some(l) = self.lugar(id) {
            invalidar(self.telas[l.tela].hwnd, Some(&self.quadro_da_caixa(l)));
        }
    }

    /// As caixas desta faixa: vêm antes dos ícones.
    pub(super) fn pintar_caixas(&self, t: usize, f: &mut Folha, x0: i32, y0: i32) {
        let nesta = RECT { left: x0, top: y0, right: x0 + f.w, bottom: y0 + f.h };
        let no = |r: RECT| RECT { left: r.left - x0, top: r.top - y0, right: r.right - x0, bottom: r.bottom - y0 };
        let (tela, k) = (&self.telas[t], self.telas[t].k);
        for l in self.cx.lugares.iter().filter(|l| l.tela == t) {
            let q = self.quadro_da_caixa(l);
            let Some(x) = self.cx.guardadas.uma(l.id).filter(|_| cruza(&q, &nesta)) else { continue };
            let (r, raio) = (no(q), (8. * k) as i32);
            // A beira clara é o que sobra em volta do fundo escuro.
            let fio = k.round().max(1.) as i32;
            f.redondo(r, raio, 0xffffff, 34);
            f.redondo(RECT { left: r.left + fio, top: r.top + fio, right: r.right - fio, bottom: r.bottom - fio }, raio - fio, 0x0b0d12, 140);
            let (alto, d) = ((TITULO * k) as i32, (10. * k) as i32);
            let quantos = self.cx.quantos.get(&l.id).copied().unwrap_or(0);
            let nome = if l.fechada && quantos > 0 { format!("{} ({quantos})", x.nome) } else { x.nome.clone() };
            let topo = r.top + (alto - tela.letras.linha) / 2;
            if !self.edicao.as_ref().is_some_and(|e| e.chave == chave_da_caixa(l.id)) {
                tela.letras.escrever(f, &nome, RECT { left: r.left + d, top: topo, right: r.right - d, bottom: topo + tela.letras.linha });
            }
            if l.fechada {
                continue;
            }
            f.cobrir(RECT { left: r.left + d, top: r.top + alto - fio, right: r.right - d, bottom: r.top + alto }, 0xffffff, 26);
            let m = no(self.miolo(l));
            if quantos == 0 {
                let diz = match &x.dentro {
                    Dentro::Soltos(_) => "Arraste ícones para cá",
                    Dentro::Pasta(p) => match self.cx.lidas.get(&motor::chave_de(p)) {
                        None => "Abrindo…",
                        Some(None) => "A pasta não abriu",
                        Some(_) => "Vazia",
                    },
                };
                let y = (m.top + m.bottom - tela.letras.linha) / 2;
                tela.letras.escrever(f, diz, RECT { left: m.left, top: y, right: m.right, bottom: y + tela.letras.linha });
            }
            let inteiro = quantos.div_ceil(l.w.max(1) as usize) as i32 * self.grades[t].celula.1 as i32;
            let cabe = m.bottom - m.top;
            if inteiro > cabe {
                let pega = (cabe * cabe / inteiro).max((18. * k) as i32).min(cabe);
                let rolada = self.cx.roladas.get(&l.id).copied().unwrap_or(0);
                let y = m.top + ((cabe - pega) as i64 * rolada as i64 / (inteiro - cabe) as i64) as i32;
                let largo = (3. * k).round() as i32;
                f.redondo(RECT { left: m.right - largo, top: y, right: m.right, bottom: y + pega }, largo / 2, 0xffffff, 110);
            }
        }
    }

    /// Para onde vai a caixa que se arrasta: por cima de tudo.
    pub(super) fn pintar_alvo_da_caixa(&self, t: usize, f: &mut Folha, x0: i32, y0: i32) {
        let Some((l, vale)) = self.cx.mexe.as_ref().and_then(|m| m.alvo).filter(|a| a.0.tela == t) else { return };
        let r = self.quadro_da_caixa(&l);
        let r = RECT { left: r.left - x0, top: r.top - y0, right: r.right - x0, bottom: r.bottom - y0 };
        let cor = if vale { 0xffffff } else { 0xff6b60 };
        f.cobrir(r, cor, 36);
        f.moldura(r, (2. * self.telas[t].k).round() as i32, cor, 200);
    }

    /* ---- mexer nelas ---- */

    /// O botão desceu no título ou na beira de uma caixa?
    pub(super) fn pegar_caixa(&mut self, t: usize, p: (i32, i32)) -> bool {
        let Some((id, parte)) = self.parte_em(t, p).filter(|p| p.1 != Parte::Miolo) else { return false };
        let de = POINT { x: p.0 + self.telas[t].r.left, y: p.1 + self.telas[t].r.top };
        self.cx.mexe = Some(Mexe { id, parte, de, andou: false, alvo: None });
        true
    }
    pub(super) fn mexendo(&self) -> bool {
        self.cx.mexe.is_some()
    }

    /// O cursor andou com uma caixa na mão. `ate`: na área toda.
    pub(super) fn mexer(&mut self, ate: POINT) {
        let Some(m) = &self.cx.mexe else { return };
        let (dx, dy, antes) = (ate.x - m.de.x, ate.y - m.de.y, m.alvo);
        if !m.andou && dx.abs().max(dy.abs()) < 5 {
            return;
        }
        let Some(era) = self.lugar(m.id).copied() else { return };
        let g = &self.grades[era.tela];
        let (x, y) = g.canto(era.c, era.l);
        let alvo = match m.parte {
            Parte::Beira(bx, by) => {
                // Cada lado anda em casas inteiras, e nunca passa do outro.
                let anda = |d: i32, t: f32| (d as f32 / t).round() as i32;
                let estica = |lado: i32, d: i32, de: u16, n: u16, cabe: u16| {
                    let (a, z) = (de as i32, de as i32 + n as i32);
                    match lado {
                        -1 => ((a + d).clamp(0, (z - 2).max(0)) as u16, z),
                        1 => (de, (z + d).clamp((a + 2).min(cabe as i32), cabe as i32)),
                        _ => (de, z),
                    }
                };
                let (c, z) = estica(bx, anda(dx, g.celula.0), era.c, era.w, g.colunas);
                let (l, b) = estica(by, anda(dy, g.celula.1), era.l, era.h, g.linhas);
                Lugar { c, l, w: (z - c as i32).max(1) as u16, h: (b - l as i32).max(1) as u16, ..era }
            }
            _ => {
                let Some(t) = self.telas.iter().position(|t| unsafe { PtInRect(&t.r, ate) }.as_bool()) else { return };
                let (de, para, g2) = (&self.telas[era.tela].r, &self.telas[t].r, &self.grades[t]);
                let (px, py) = (x + (de.left - para.left + dx) as f32, y + (de.top - para.top + dy) as f32);
                let (c, l) = g2.casa_em(px + g2.celula.0 / 2., py + g2.celula.1 / 2.);
                let (w, h) = (era.w.min(g2.colunas), era.h.min(g2.linhas));
                Lugar { tela: t, c: c.min(g2.colunas - w), l: l.min(g2.linhas - h), w, h, ..era }
            }
        };
        let vale = !self.cx.lugares.iter().any(|o| o.id != alvo.id && o.cruza(&alvo));
        let novo = Some((alvo, vale));
        if let Some(m) = &mut self.cx.mexe {
            (m.andou, m.alvo) = (true, novo);
        }
        if novo != antes {
            for (l, _) in antes.iter().chain(&novo) {
                invalidar(self.telas[l.tela].hwnd, Some(&self.quadro_da_caixa(l)));
            }
        }
    }

    /// Soltou a caixa: ela fica onde se mostrou, se cabe.
    pub(super) fn soltar_caixa(&mut self) {
        let Some(m) = self.cx.mexe.take() else { return };
        let Some((l, vale)) = m.alvo else { return };
        if vale {
            let tela = self.grades[l.tela].id.clone();
            if let Some(x) = self.cx.guardadas.uma_mut(m.id) {
                (x.tela, x.c, x.l) = (tela, l.c, l.l);
                if let Parte::Beira(..) = m.parte {
                    x.w = l.w;
                    // Recolhida, a altura é a do título; a de verdade fica guardada.
                    if !x.fechada {
                        x.h = l.h;
                    }
                }
            }
            self.guardar_caixas();
        }
        self.assentar();
        self.repintar_tudo();
    }
    pub(super) fn largar_caixa(&mut self) -> bool {
        self.cx.mexe.take().is_some()
    }

    /// Depois de mudar o que há guardado.
    fn caixas_mudaram(&mut self) {
        self.guardar_caixas();
        self.assentar();
        self.repintar_tudo();
    }

    pub(super) fn abrir_ou_fechar(&mut self, id: u32) {
        if let Some(x) = self.cx.guardadas.uma_mut(id) {
            x.fechada = !x.fechada;
            self.caixas_mudaram();
        }
    }

    /// O duplo clique no vazio: todas somem, ou voltam. `false`: não há nenhuma.
    pub(super) fn ver_ou_esconder(&mut self) -> bool {
        if self.cx.guardadas.v.is_empty() {
            return false;
        }
        self.cx.guardadas.escondidas = !self.cx.guardadas.escondidas;
        self.caixas_mudaram();
        let fica: HashSet<String> = self.escolhidos.iter().filter(|c| self.alcanca(c)).cloned().collect();
        self.trocar_escolha(fica);
        true
    }

    /// Uma caixa nova perto de `casa`. `None`: não há vão para ela.
    pub(super) fn nova_caixa(&mut self, casa: Casa, nome: String, dentro: Dentro) -> Option<u32> {
        let g = self.grades.get(casa.tela)?;
        // A pasta que já tem caixa não ganha outra.
        if let Dentro::Pasta(p) = &dentro {
            let chave = motor::chave_de(p);
            if let Some(x) = self.cx.guardadas.v.iter().find(|x| matches!(&x.dentro, Dentro::Pasta(p) if motor::chave_de(p) == chave)) {
                return Some(x.id);
            }
        }
        let quantos = if let Dentro::Soltos(v) = &dentro { v.len() } else { 9 };
        let id = self.cx.guardadas.v.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        let alta = (quantos.div_ceil(3) as u16 + 1).clamp(2, 5);
        let ja = lugares(&Caixas { escondidas: false, ..self.cx.guardadas.clone() }, &self.grades);
        let l = [(3, alta), (3, 3), (3, 2), (2, 2)].into_iter().find_map(|(w, h)| {
            let (c, l) = (casa.c.min(g.colunas.saturating_sub(w)), casa.l.min(g.linhas.saturating_sub(h)));
            vao(&ja, &self.grades, Lugar { id, tela: casa.tela, c, l, w, h, fechada: false })
        })?;
        let tela = g.id.clone();
        self.cx.guardadas.escondidas = false;
        if let Dentro::Soltos(v) = &dentro {
            self.cx.guardadas.tirar(v);
        }
        self.cx.guardadas.v.push(Caixa { id, nome, tela, c: l.c, l: l.l, w: l.w, h: l.h, fechada: false, dentro });
        self.ler_caixas(None);
        self.caixas_mudaram();
        Some(id)
    }

    /// Some só a caixa: os ícones voltam para a área, e a pasta fica como está.
    pub(super) fn desfazer_caixa(&mut self, id: u32) {
        self.cx.guardadas.v.retain(|x| x.id != id);
        self.cx.roladas.remove(&id);
        self.guardar_caixas();
        self.ler_caixas(Some(&[]));
        // Os que vinham da pasta dela saem da lista.
        self.recompor();
        self.assentar();
        self.repintar_tudo();
    }

    pub(super) fn nome_da_caixa(&self, id: u32) -> Option<String> {
        self.cx.guardadas.uma(id).map(|x| x.nome.clone())
    }
    pub(super) fn batizar_caixa(&mut self, id: u32, nome: &str) {
        let nome: String = nome.trim().chars().take(80).collect();
        if let Some(x) = self.cx.guardadas.uma_mut(id).filter(|x| !nome.is_empty() && x.nome != nome) {
            x.nome = nome;
            self.guardar_caixas();
        }
        self.repintar_caixa(id);
    }
    /// Onde se escreve o nome dela, na janela: a tela e o retângulo.
    pub(super) fn lugar_do_titulo(&self, id: u32) -> Option<(usize, RECT)> {
        let l = self.lugar(id)?;
        let (r, k) = (self.quadro_da_caixa(l), self.telas[l.tela].k);
        let (linha, d) = (self.telas[l.tela].letras.linha + (4. * k) as i32, (10. * k) as i32);
        let y = r.top + (((TITULO * k) as i32 - linha) / 2).max(0);
        Some((l.tela, RECT { left: r.left + d, top: y, right: r.right - d, bottom: y + linha }))
    }

    /// O arquivo mudou de nome: continua na mesma caixa.
    pub(super) fn renomear_na_caixa(&mut self, de: &str, para: &str) {
        if self.cx.guardadas.renomear(de, para) {
            self.guardar_caixas();
        }
    }

    /// Tira estes das caixas, de volta para a grade.
    pub(super) fn tirar_das_caixas(&mut self, chaves: &[String]) {
        if self.cx.guardadas.tirar(chaves) {
            self.caixas_mudaram();
        }
    }

    /// Põe estes numa caixa de ícones soltos. `em`: o ponto da janela em que se soltou.
    pub(super) fn por_na_caixa(&mut self, id: u32, chaves: &[String], em: Option<(i32, i32)>) {
        if chaves.is_empty() {
            return;
        }
        let antes = em.zip(self.lugar(id).copied()).filter(|(_, l)| !l.fechada).and_then(|(p, l)| {
            let (m, alto) = (self.miolo(&l), self.grades[l.tela].celula.1 as i32);
            let linha = (p.1 - m.top + self.cx.roladas.get(&id).copied().unwrap_or(0)).max(0) / alto.max(1);
            let coluna = ((p.0 - m.left).max(0) / self.passo(&l)).min(l.w as i32 - 1);
            let mut n = (linha * l.w as i32 + coluna) as usize;
            // O primeiro dali em diante que não está sendo levado.
            loop {
                let c = self.cx.nas.iter().find(|(_, v)| **v == (id, n))?.0;
                if !chaves.contains(c) {
                    return Some(c.clone());
                }
                n += 1;
            }
        });
        self.cx.guardadas.por(id, chaves, antes.as_deref());
        self.caixas_mudaram();
    }

    /// O que chegou agora por um pedido feito numa caixa de ícones soltos fica nela.
    pub(super) fn guardar_novos(&mut self, tinha: &HashSet<String>) {
        let Some((id, _)) = self.cx.perto.filter(|p| p.1 > Instant::now()) else { return };
        let novos: Vec<String> = self.cx.da_area.iter().filter(|c| !tinha.contains(&c.chave)).map(|c| c.chave.clone()).collect();
        if !novos.is_empty() {
            self.cx.guardadas.por(id, &novos, None);
            self.guardar_caixas();
        }
    }

    pub(super) fn arrumar_caixa(&mut self, id: u32, por: Arrumar) {
        let chaves: HashMap<&str, usize> = {
            let mut v: Vec<&Coisa> = self.cx.da_area.iter().collect();
            motor::em_ordem(&mut v, por);
            v.into_iter().enumerate().map(|(i, c)| (c.chave.as_str(), i)).collect()
        };
        if let Some(Caixa { dentro: Dentro::Soltos(v), .. }) = self.cx.guardadas.uma_mut(id) {
            v.sort_by_key(|c| chaves.get(c.as_str()).copied().unwrap_or(usize::MAX));
        }
        self.caixas_mudaram();
    }

    /// Dos escolhidos, os que são da pasta de uma caixa: soltos fora dela, o arquivo muda de lugar.
    pub(super) fn de_fora(&self) -> Vec<PathBuf> {
        self.escolhidas().into_iter().filter(|c| self.cx.de_pasta.contains(&c.chave)).map(|c| c.caminho.clone()).collect()
    }
    pub(super) fn da_area_mesmo(&self) -> Vec<String> {
        self.escolhidas().into_iter().filter(|c| !self.cx.de_pasta.contains(&c.chave)).map(|c| c.chave.clone()).collect()
    }
}

/// O nome da caixa em edição, entre as chaves dos ícones: nenhum caminho começa assim.
pub(super) fn chave_da_caixa(id: u32) -> String {
    format!("caixa:{id}")
}
pub(super) fn id_da_chave(chave: &str) -> Option<u32> {
    chave.strip_prefix("caixa:")?.parse().ok()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn grade(id: &str, principal: bool) -> Grade {
        Grade { id: id.into(), principal, colunas: 10, linhas: 6, celula: (100., 100.), origem: (0., 0.), icone: 48., k: 1., tapadas: HashSet::new() }
    }
    fn caixa(id: u32, tela: &str, (c, l, w, h): (u16, u16, u16, u16)) -> Caixa {
        Caixa { id, nome: format!("Caixa {id}"), tela: tela.into(), c, l, w, h, fechada: false, dentro: Dentro::Soltos(Vec::new()) }
    }

    #[test]
    fn o_arquivo_vai_e_volta() {
        let p = std::env::temp_dir().join(format!("matrix-caixas-{}", std::process::id()));
        let a = Caixas::arquivo(&p.join("area.json"));
        assert!(a.ends_with("area-caixas.json"));
        let mut x = Caixas { v: vec![caixa(1, r"\\?\DISPLAY#1", (1, 2, 3, 4)), caixa(7, "b", (0, 0, 2, 2))], escondidas: true };
        x.v[0].dentro = Dentro::Soltos(vec![r"c:\ç ã.txt".into(), "::{1}".into()]);
        (x.v[1].dentro, x.v[1].fechada) = (Dentro::Pasta(r"D:\Fotos & cia".into()), true);
        x.gravar(&a).unwrap();
        x.gravar(&a).unwrap();
        assert_eq!(Caixas::ler(&a), x);
        for torto in ["", "[]", r#"{"caixas":[1,{"id":1},{"id":2,"c":1,"l":1,"w":0,"h":1,"itens":[]},{"id":3,"c":-1,"l":1,"w":1,"h":1,"itens":[]},{"id":4,"c":99999,"l":1,"w":1,"h":1,"itens":[]}]}"#] {
            std::fs::write(&a, torto).unwrap();
            assert_eq!(Caixas::ler(&a), Caixas::default(), "{torto}");
        }
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn nenhuma_fica_por_cima_de_outra() {
        let telas = [grade("a", true), grade("b", false)];
        let mut x = Caixas { v: vec![caixa(1, "a", (0, 0, 3, 3)), caixa(2, "b", (1, 1, 3, 3)), caixa(3, "sumiu", (1, 1, 3, 3)), caixa(4, "a", (9, 5, 40, 40))], escondidas: false };
        let v = lugares(&x, &telas);
        assert_eq!((v[0].tela, v[1].tela, v[2].tela), (0, 1, 0), "a tela que sumiu empresta a principal");
        assert!(!v[2].cruza(&v[0]) && (v[2].c, v[2].l) != (1, 1));
        assert_eq!((v[3].c, v[3].w, v[3].h), (0, 10, 6), "maior que a tela: ela toda");
        // Só o título ocupa uma linha.
        x.v[0].fechada = true;
        assert_eq!(lugares(&x, &telas)[0].casas().count(), 3);
        x.escondidas = true;
        assert!(lugares(&x, &telas).is_empty() && lugares(&Caixas::default(), &[]).is_empty());
    }

    #[test]
    fn a_parte_sob_o_cursor() {
        let r = RECT { left: 100, top: 100, right: 400, bottom: 400 };
        assert_eq!(parte(&r, 1., false, (99, 200)), None);
        assert_eq!(parte(&r, 1., false, (101, 101)), Some(Parte::Beira(-1, -1)));
        assert_eq!(parte(&r, 1., false, (399, 250)), Some(Parte::Beira(1, 0)));
        assert_eq!(parte(&r, 1., false, (250, 398)), Some(Parte::Beira(0, 1)));
        assert_eq!(parte(&r, 1., false, (250, 115)), Some(Parte::Titulo));
        assert_eq!(parte(&r, 1., false, (250, 250)), Some(Parte::Miolo));
        assert_eq!(parte(&RECT { bottom: 130, ..r }, 1., true, (250, 128)), Some(Parte::Titulo), "recolhida, não estica para baixo");
    }

    #[test]
    fn um_icone_mora_numa_caixa_so() {
        let mut x = Caixas { v: vec![caixa(1, "a", (0, 0, 3, 3)), caixa(2, "a", (4, 0, 3, 3))], escondidas: false };
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let itens = |x: &Caixas, id| match &x.uma(id).unwrap().dentro {
            Dentro::Soltos(v) => v.clone(),
            _ => unreachable!(),
        };
        x.por(1, &s(&["a", "b", "c"]), None);
        x.por(2, &s(&["b"]), None);
        assert_eq!((itens(&x, 1), itens(&x, 2)), (s(&["a", "c"]), s(&["b"])));
        x.por(1, &s(&["c", "b"]), Some("a"));
        assert_eq!((itens(&x, 1), itens(&x, 2)), (s(&["c", "b", "a"]), s(&[])));
        assert!(x.renomear("b", "novo") && !x.renomear("nada", "x"));
        assert_eq!(itens(&x, 1), s(&["c", "b", "novo", "a"]));
        assert!(x.tirar(&s(&["a"])) && !x.tirar(&s(&["a"])));
    }
}
