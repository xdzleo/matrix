//! UM TEXTO PARA LER E DOIS BOTÕES, na tela do jogo que está abrindo: o contrato de uso da Steam e os
//! avisos dela ("pegue um controle"). Antes cada um era uma janela da Steam, com o ponteiro do mouse.
//!
//! Cima e baixo rolam, esquerda e direita trocam de botão, A aperta e B desiste. O mouse clica no botão.
use crate::contrato_steam::Contrato;
use crate::game_session::Game;
use crate::{layout::{Fonts, QuadList, UiState}, text::Atlas};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Clone, Debug)]
pub enum Texto { Vindo, Pronto(Vec<String>), Falhou(String) }

#[derive(Clone, Debug)]
pub enum Assunto {
    /// Os contratos que faltam, e em qual deles a pessoa está. Só no fim de todos o jogo abre.
    Contratos { lista: Vec<Contrato>, atual: usize },
    /// Um aviso da Steam que se responde com "jogar assim mesmo".
    Aviso,
    /// Ela está instalando uma peça do jogo e não acaba: esperar (o primeiro botão) ou jogar sem ela.
    Espera,
    /// O Windows recusou o jogo com este mod na pasta: guardar o arquivo e jogar.
    Mod(std::path::PathBuf),
}

#[derive(Clone, Debug)]
pub struct Quadro {
    /// O número deste quadro: a resposta de uma thread só vale para o que a pediu.
    pub vez: u64,
    pub jogo: Game,
    pub assunto: Assunto,
    pub titulo: String,
    pub texto: Texto,
    /// Anotando o aceite na Steam: os botões esperam.
    pub ocupado: bool,
    /// O que deu errado ao aceitar.
    pub erro: String,
    /// 0: o botão que joga. 1: agora não.
    pub foco: usize,
    de: f32,
    alvo: f32,
    andou: Instant,
    surgiu: Instant,
    linhas: RefCell<(u32, Vec<String>)>,
    fundo: std::cell::Cell<f32>,
}

/// O que a pessoa fez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acao { Nada, Aceitar, TentarDeNovo, Desistir }

const ROLA: f32 = 0.16;
static VEZ: AtomicU64 = AtomicU64::new(1);

impl Quadro {
    fn novo(jogo: Game, assunto: Assunto, titulo: String, texto: Texto) -> Self {
        Self { vez: VEZ.fetch_add(1, Ordering::Relaxed), jogo, assunto, titulo, texto, ocupado: false, erro: String::new(), foco: 0, de: 0.0, alvo: 0.0,
            andou: Instant::now(), surgiu: Instant::now(), linhas: RefCell::new((0, Vec::new())), fundo: std::cell::Cell::new(0.0) }
    }
    pub fn contratos(jogo: Game, lista: Vec<Contrato>) -> Self {
        let titulo = titulo_de(0, lista.len());
        Self::novo(jogo, Assunto::Contratos { lista, atual: 0 }, titulo, Texto::Vindo)
    }
    pub fn aviso(jogo: Game, titulo: &str, texto: &str) -> Self {
        Self::novo(jogo, Assunto::Aviso, titulo.into(), Texto::Pronto(texto.lines().map(str::to_string).collect()))
    }
    pub fn espera(jogo: Game, titulo: &str, texto: &str) -> Self {
        Self::novo(jogo, Assunto::Espera, titulo.into(), Texto::Pronto(texto.lines().map(str::to_string).collect()))
    }
    pub fn com_mod(jogo: Game, arquivo: std::path::PathBuf, motivo: &str, anti_cheat: Option<&str>) -> Self {
        let nome = arquivo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let porque = anti_cheat.map_or(String::new(), |a| format!(" Ele usa {a}, que não aceita esse tipo de arquivo."));
        let texto = format!("{motivo}\n\nHá um ReShade na pasta do jogo, o {nome}.{porque}\n\nO Matrix pode guardar esse arquivo ali mesmo, com o nome {nome}.guardado, e abrir o jogo sem ele. Nada é apagado: para usar o ReShade de novo, é só voltar o nome.");
        Self::novo(jogo, Assunto::Mod(arquivo), "O jogo não abre com o ReShade".into(), Texto::Pronto(texto.lines().map(str::to_string).collect()))
    }
    pub fn mod_dele(&self) -> Option<&std::path::Path> { if let Assunto::Mod(p) = &self.assunto { Some(p) } else { None } }
    pub fn de_espera(&self) -> bool { matches!(self.assunto, Assunto::Espera) }
    /// O contrato que está na tela.
    pub fn contrato(&self) -> Option<&Contrato> {
        match &self.assunto { Assunto::Contratos { lista, atual } => lista.get(*atual), Assunto::Aviso | Assunto::Espera | Assunto::Mod(_) => None }
    }
    /// Este foi lido e aceito: vem o próximo (`true`), ou eram todos.
    pub fn proximo(&mut self) -> bool {
        let Assunto::Contratos { lista, atual } = &mut self.assunto else { return false };
        if *atual + 1 >= lista.len() { return false; }
        *atual += 1;
        self.titulo = titulo_de(*atual, lista.len());
        self.por(Texto::Vindo);
        true
    }
    pub fn por(&mut self, t: Texto) {
        self.texto = t;
        self.vez = VEZ.fetch_add(1, Ordering::Relaxed);
        (self.de, self.alvo, self.foco) = (0.0, 0.0, 0);
        self.erro.clear();
        self.linhas.borrow_mut().0 = 0;
    }
    pub fn anda(&self) -> bool {
        self.andou.elapsed().as_secs_f32() < ROLA + 0.05 || self.surgiu.elapsed().as_secs_f32() < 0.5
    }
    fn rolagem(&self) -> f32 {
        let t = (self.andou.elapsed().as_secs_f32() / ROLA).clamp(0.0, 1.0);
        self.de + (self.alvo - self.de) * (1.0 - (1.0 - t).powi(3))
    }
    /// Em linhas de texto; negativo sobe.
    pub fn rolar(&mut self, linhas: f32) {
        let novo = (self.alvo + linhas).clamp(0.0, self.fundo.get().max(0.0));
        if novo != self.alvo { self.de = self.rolagem(); self.alvo = novo; self.andou = Instant::now(); }
    }
    pub fn apertar(&self) -> Acao {
        if self.ocupado { return Acao::Nada; }
        if self.de_espera() { return if self.foco == 1 { Acao::Aceitar } else { Acao::Desistir }; }
        match (self.foco, &self.texto) {
            (1, _) => Acao::Desistir,
            (_, Texto::Pronto(_)) => Acao::Aceitar,
            (_, Texto::Falhou(_)) => Acao::TentarDeNovo,
            // NÃO SE ACEITA O QUE NÃO SE VIU: sem o texto na tela, o botão não vale.
            (_, Texto::Vindo) => Acao::Nada,
        }
    }
    fn rotulo(&self) -> &'static str {
        match (&self.texto, &self.assunto) {
            (Texto::Falhou(_), _) => "Tentar de novo",
            (_, Assunto::Aviso) => "Jogar assim mesmo",
            (_, Assunto::Espera) => "Esperar",
            (_, Assunto::Mod(_)) => "Guardar o mod e jogar",
            (_, Assunto::Contratos { lista, atual }) => if atual + 1 < lista.len() { "Aceitar" } else { "Aceitar e jogar" },
        }
    }
    fn segundo(&self) -> &'static str { if self.de_espera() { "Jogar sem esperar" } else { "Agora não" } }
    /// O botão debaixo do ponteiro.
    pub fn em(&self, x: f32, y: f32, w: f32, h: f32) -> Option<usize> {
        (0..2).find(|&i| { let r = botao(i, w, h); x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3] })
    }
}

/// O nome da ficha é "Dying Light EULA", que não diz nada a quem joga.
fn titulo_de(n: usize, de: usize) -> String {
    if de > 1 { format!("Contrato de uso ({} de {de})", n + 1) } else { "Contrato de uso".into() }
}

fn escala(w: f32, h: f32) -> f32 { (w / 1920.0).min(h / 1080.0) }
fn botao(i: usize, w: f32, h: f32) -> [f32; 4] {
    let s = escala(w, h);
    [96.0 * s + i as f32 * 384.0 * s, h - 196.0 * s, 364.0 * s, 74.0 * s]
}

#[allow(clippy::too_many_arguments)]
pub fn desenhar(q: &Quadro, list: &mut QuadList, atlas: &Atlas, fonts: &Fonts, ui: &UiState, w: f32, h: f32, o: f32) {
    let s = escala(w, h);
    let t = (q.surgiu.elapsed().as_secs_f32() / 0.30).clamp(0.0, 1.0);
    let o = o * if ui.motion.reduced { 1.0 } else { t * t * (3.0 - 2.0 * t) };
    let branco = |a: f32| [1.0, 1.0, 1.0, a * o];
    list.rect(0.0, 0.0, w, h, [0.012, 0.014, 0.020, 0.88 * o], 0.0);
    let (titulo, corpo, linha) = (atlas.font(fonts.detail_title), atlas.font(fonts.sub), atlas.font(fonts.chip_bold));
    let x = 96.0 * s;
    let mut y = 72.0 * s;
    list.text(corpo, x, y, &corpo.elide(&q.jogo.name, w - x * 2.0), branco(0.66));
    y += corpo.line_height + 4.0 * s;
    list.text(titulo, x, y, &titulo.elide(&q.titulo, w - x * 2.0), branco(1.0));
    y += titulo.line_height + 22.0 * s;

    let (topo, pe) = (y, h - 232.0 * s);
    let largura = (1240.0 * s).min(w - x * 2.0 - 40.0 * s);
    let passo = corpo.line_height * 1.16;
    let cabem = ((pe - topo) / passo).floor().max(1.0);
    match &q.texto {
        Texto::Vindo => { list.text(corpo, x, topo, "Baixando o texto…", branco(0.80)); }
        Texto::Falhou(e) => for (n, l) in corpo.wrap(e, largura, 4).iter().enumerate() { list.text(corpo, x, topo + n as f32 * passo, l, [1.0, 0.83, 0.36, o]); },
        Texto::Pronto(v) => {
            let mut feitas = q.linhas.borrow_mut();
            // Quebrado uma vez por largura: um contrato tem cinquenta mil letras.
            let chave = (largura as u32).max(1);
            if feitas.0 != chave {
                feitas.0 = chave;
                feitas.1 = v.iter().flat_map(|l| if l.is_empty() { vec![String::new()] } else { corpo.wrap(l, largura, 4000) }).collect();
            }
            q.fundo.set((feitas.1.len() as f32 - cabem).max(0.0));
            let r = q.rolagem().clamp(0.0, q.fundo.get());
            // A faixa é uma por quadro: vale a última dita, e esta tela cobre tudo.
            list.set_clip_band(topo, topo + cabem * passo);
            list.set_clip_feather(if r > 0.01 { 26.0 * s } else { 0.0 }, if r < q.fundo.get() - 0.01 { 26.0 * s } else { 0.0 });
            list.clipped(|list| for (i, l) in feitas.1.iter().enumerate().skip(r as usize).take(cabem as usize + 2) {
                if !l.is_empty() { list.text(corpo, x, topo + (i as f32 - r) * passo, l, branco(0.90)); }
            });
            if q.fundo.get() > 0.0 {
                let (alto, tudo) = (cabem * passo, feitas.1.len() as f32);
                let barra = (alto * cabem / tudo).max(40.0 * s);
                let bx = x + largura + 30.0 * s;
                list.rect(bx, topo, 6.0 * s, alto, branco(0.12), 3.0 * s);
                list.rect(bx, topo + (alto - barra) * r / q.fundo.get(), 6.0 * s, barra, branco(0.70), 3.0 * s);
            }
        }
    }

    let vale = !q.ocupado && !matches!(q.texto, Texto::Vindo);
    for (i, nome) in [q.rotulo(), q.segundo()].into_iter().enumerate() {
        let r = botao(i, w, h);
        let foco = q.foco == i && !q.ocupado;
        let a = if i == 0 && !vale { 0.40 } else { 1.0 };
        list.rect(r[0], r[1], r[2], r[3], branco(if foco { 0.96 * a } else { 0.14 }), 10.0 * s);
        let c = if foco { 0.0 } else { 1.0 };
        let nome = linha.elide(nome, r[2] - 40.0 * s);
        list.text(linha, r[0] + (r[2] - linha.measure(&nome)) * 0.5, r[1] + (r[3] - linha.line_height) * 0.5, &nome, [c, c, c, a * o]);
    }
    let y = h - 92.0 * s;
    if q.ocupado { list.text(corpo, x, y, "Avisando a Steam…", branco(0.86)); }
    else if !q.erro.is_empty() { list.text(corpo, x, y, &corpo.elide(&q.erro, w - x * 2.0), [1.0, 0.83, 0.36, o]); }
    else {
        let dica = if q.de_espera() { "[A]  Escolher     [B]  Esperar" } else if q.fundo.get() > 0.0 { "[A]  Escolher     [B]  Agora não     Cima e baixo: ler     LB e RB: página" } else { "[A]  Escolher     [B]  Agora não" };
        list.prompt(corpo, ui, x, y, dica, branco(0.80));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(n: &str) -> Contrato { Contrato { id: n.into(), nome: n.into(), versao: 1, ..Default::default() } }
    #[test]
    fn so_se_aceita_o_que_esta_na_tela() {
        let mut q = Quadro::contratos(Game::default(), vec![c("A"), c("B")]);
        assert_eq!((q.titulo.as_str(), q.apertar(), q.rotulo()), ("Contrato de uso (1 de 2)", Acao::Nada, "Aceitar"));
        q.por(Texto::Falhou("sem internet".into()));
        assert_eq!((q.apertar(), q.rotulo()), (Acao::TentarDeNovo, "Tentar de novo"));
        q.por(Texto::Pronto(vec!["linha".into()]));
        assert_eq!(q.apertar(), Acao::Aceitar);
        q.ocupado = true;
        assert_eq!(q.apertar(), Acao::Nada);
        q.ocupado = false;
        let antes = q.vez;
        assert!(q.proximo() && q.vez != antes);
        assert_eq!((q.titulo.as_str(), q.apertar(), q.rotulo()), ("Contrato de uso (2 de 2)", Acao::Nada, "Aceitar e jogar"));
        assert!(!q.proximo());
        q.foco = 1;
        assert_eq!(q.apertar(), Acao::Desistir);
    }
    #[test]
    fn o_mouse_acha_os_botoes_e_a_rolagem_para_no_fim() {
        let mut e = Quadro::espera(Game::default(), "Instalando", "um");
        assert_eq!((e.apertar(), e.rotulo(), e.segundo()), (Acao::Desistir, "Esperar", "Jogar sem esperar"));
        e.foco = 1;
        assert_eq!(e.apertar(), Acao::Aceitar);
        let m = Quadro::com_mod(Game::default(), "C:/J/dxgi.dll".into(), "não abriu", Some("Easy Anti-Cheat"));
        assert_eq!((m.apertar(), m.rotulo(), m.segundo(), m.contrato().is_none()), (Acao::Aceitar, "Guardar o mod e jogar", "Agora não", true));
        assert!(matches!(&m.texto, Texto::Pronto(v) if v.iter().any(|l| l.contains("dxgi.dll.guardado"))));
        let mut q = Quadro::aviso(Game::default(), "Aviso", "um\ndois");
        for (w, h) in [(1920.0, 1080.0), (3840.0, 2160.0), (1280.0, 800.0)] {
            for i in 0..2 { let r = botao(i, w, h); assert!(r[0] + r[2] < w && r[1] + r[3] < h); assert_eq!(q.em(r[0] + 2.0, r[1] + 2.0, w, h), Some(i)); }
            assert_eq!(q.em(1.0, 1.0, w, h), None);
        }
        q.rolar(5.0);
        assert_eq!(q.alvo, 0.0, "cabe inteiro: não rola");
        q.fundo.set(3.0);
        q.rolar(5.0);
        assert_eq!(q.alvo, 3.0);
        q.rolar(-9.0);
        assert_eq!(q.alvo, 0.0);
    }
}
