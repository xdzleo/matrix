//! AS CONFIGURAÇÕES DO MATRIX, ARRUMADAS PELO QUE A PESSOA PROCURA: cinco grupos no trilho, e dentro de cada
//! página as opções em blocos com título.
//!
//! O QUE É DAQUI é só a ordem. A seção, a linha e o que cada uma faz são as de sempre (`settings_screen`): o foco
//! continua sendo `settings_section` e `settings_action`, e o laço executa a mesma linha que executaria nos outros
//! temas. O tema Xbox já fazia assim (`xbox_ajustes`). Uma página junta linhas de mais de uma seção, e uma seção
//! pode estar em mais de uma página; cada linha está numa só (há teste).
use crate::{
    layout::{SettingsSection as Secao, UiState},
    settings_screen::{self as lista, Focus},
    system_icons as icon,
    temas::Tema,
};

pub type Linha = (Secao, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qual { Jogos, Steam, Baixar, Xbox, Nuvem, Controle, Atalhos, Celular, Telas, Barra, Temas, Som, Notificacoes, Ligar, Bloqueio, Seguranca, Sistema }

pub struct Pagina {
    pub qual: Qual,
    /// O título do grupo, na primeira página dele.
    pub grupo: &'static str,
    pub titulo: &'static str,
    pub glifo: char,
    /// A seção do estado que a página mostra no alto, e a que o laço relê ao entrar nela.
    pub secao: Secao,
}

const fn p(qual: Qual, grupo: &'static str, titulo: &'static str, glifo: char, secao: Secao) -> Pagina {
    Pagina { qual, grupo, titulo, glifo, secao }
}

pub const PAGINAS: [Pagina; 17] = [
    p(Qual::Jogos, "JOGOS", "Ao abrir um jogo", icon::PLAY, Secao::Aplicativos),
    p(Qual::Baixar, "", "Fontes e downloads", icon::DOWNLOAD, Secao::Downloads),
    p(Qual::Steam, "", "Steam", icon::SHOP, Secao::Aplicativos),
    p(Qual::Xbox, "", "Xbox", icon::ACCOUNT, Secao::Xbox),
    p(Qual::Nuvem, "", "Saves na nuvem", icon::CLOUD, Secao::Nuvem),
    p(Qual::Telas, "TELA E VISUAL", "Telas", icon::MONITOR, Secao::Tela),
    p(Qual::Temas, "", "Temas", icon::STAR, Secao::Temas),
    p(Qual::Som, "", "Som e animações", icon::VOLUME, Secao::Som),
    p(Qual::Notificacoes, "", "Notificações", icon::TAG, Secao::Notificacoes),
    p(Qual::Controle, "CONTROLE E TECLADO", "Controle e aparelhos", icon::GAME, Secao::Controle),
    p(Qual::Atalhos, "", "Atalhos do teclado", icon::SPEED, Secao::Som),
    p(Qual::Celular, "", "Celular", icon::PHONE, Secao::Celular),
    p(Qual::Barra, "O PC", "Barra e janelas", icon::APPS, Secao::Som),
    p(Qual::Ligar, "", "Ligar e energia", icon::POWER, Secao::Energia),
    p(Qual::Bloqueio, "", "Tela de bloqueio", icon::CLOCK, Secao::Bloqueio),
    p(Qual::Seguranca, "", "Segurança do Windows", icon::KEY, Secao::Seguranca),
    p(Qual::Sistema, "", "Sistema", icon::SETTINGS, Secao::Sistema),
];

/// O tema usa esta tela? Xbox, PS5ish e 360 têm a deles.
pub fn nossa(ui: &UiState) -> bool {
    matches!(ui.tema, Tema::Tungsten | Tema::Blades)
}

/// As linhas do bloqueio e da energia mudam com o PC: o bloco de cada uma vem do que ela faz, e não do número.
fn da_tranca(ui: &UiState, secao: Secao, bloco: usize) -> Vec<Linha> {
    use crate::bloqueio::no_matrix::Faz;
    let de = |f: Faz| match f {
        Faz::Suspender | Faz::Hibernar | Faz::ReiniciarAForca => 0,
        Faz::Ligar | Faz::Agora | Faz::Testar | Faz::Minutos | Faz::AoDormir | Faz::NaTampa => 0,
        Faz::Entrada | Faz::Pin | Faz::Login | Faz::AbrirMatrix => 1,
        _ if secao == Secao::Energia => 1,
        _ => 2,
    };
    lista::da_tranca(secao, ui).into_iter().flatten().enumerate().filter(|(_, l)| de(l.faz) == bloco).map(|(i, _)| (secao, i)).collect()
}

/// Os blocos de uma página: o título e as linhas.
pub fn blocos(pagina: usize, ui: &UiState) -> Vec<(&'static str, Vec<Linha>)> {
    use Secao::*;
    let de = |s: Secao, v: &[usize]| v.iter().map(|i| (s, *i)).collect::<Vec<_>>();
    let faixa = |s: Secao, r: std::ops::Range<usize>| r.map(|i| (s, i)).collect::<Vec<_>>();
    let ate = |s: Secao| lista::action_count(s, ui);
    let junta = |a: Vec<Linha>, b: Vec<Linha>| a.into_iter().chain(b).collect::<Vec<_>>();
    let t = lista::screen_choices(ui).len();
    let tela = |v: &[usize]| v.iter().map(|i| (Tela, t + i)).collect::<Vec<_>>();
    let temas = Tema::TODOS.len();
    let mut v = match PAGINAS[pagina.min(PAGINAS.len() - 1)].qual {
        Qual::Jogos => vec![
            ("Janela do jogo", tela(&[1, 18])),
            ("Launchers", de(Aplicativos, &[4, 1, 0])),
            ("Vários jogos abertos", de(Aplicativos, &[5, 9])),
            ("Jogos clássicos", de(Emulators, &[0])),
        ],
        Qual::Baixar => vec![
            ("Downloads", de(Downloads, &[0, lista::DOWNLOADS_JUNTOS])),
            ("Conta Real-Debrid", de(Debrid, &[0, 1])),
            ("Fontes de jogos", faixa(Fontes, 0..lista::FONTES_ACTIONS)),
            ("Suas fontes", faixa(Fontes, lista::FONTES_ACTIONS..ate(Fontes))),
        ],
        Qual::Steam => vec![
            ("Conta", de(Xbox, &[3])),
            ("Durante o jogo", de(Aplicativos, &[3, 2])),
            ("Jogos do Matrix dentro da Steam", de(Aplicativos, &[6, 7, 8])),
        ],
        Qual::Xbox => vec![
            ("Perfil e conquistas", de(Xbox, &[0, 1])),
            ("Jogos de PC e Game Pass", de(Xbox, &[2])),
            ("Saves", de(Xbox, &[lista::XBOX_SAVES_TODOS])),
            ("Contas", junta(faixa(Xbox, lista::XBOX_ACTIONS..ate(Xbox)), de(Xbox, &[4]))),
        ],
        Qual::Nuvem => vec![
            ("Onde guardar", faixa(Nuvem, 0..lista::NUVEM_AUTOMATICO)),
            ("Sincronização", de(Nuvem, &[lista::NUVEM_AUTOMATICO, lista::NUVEM_TODOS])),
            ("Conta", de(Nuvem, &[lista::NUVEM_CREDENCIAL, lista::NUVEM_SAIR])),
        ],
        Qual::Controle => vec![
            ("Símbolos dos botões", de(Controle, &[0, 1, 2])),
            ("Mouse e teclado pelo controle", de(Controle, &[lista::CONTROLE_ZONA, lista::CONTROLE_TECLADO])),
            ("Aparelhos ligados", faixa(Controle, lista::CONTROLE_FIXAS..ate(Controle))),
        ],
        Qual::Atalhos => vec![
            ("Trocar e arrumar janelas", tela(&[11, 16])),
            ("Abrir", tela(&[7, 8, 13])),
            ("Copiar e recortar", tela(&[12, 10])),
            ("Em jogos online", tela(&[17])),
        ],
        Qual::Celular => vec![("", de(Celular, &[0]))],
        Qual::Telas => vec![
            ("Em qual tela o Matrix aparece", faixa(Tela, 0..t)),
            ("Jogos em mais de uma tela", junta(tela(&[0]), de(Controle, &[3]))),
        ],
        Qual::Barra => vec![
            ("Barra do Matrix", tela(&[2, 3, 14, 15])),
            ("Área de trabalho", tela(&[9, 19])),
            ("Janelas", tela(&[4, 5, 6])),
        ],
        Qual::Temas => vec![
            ("Tema", faixa(Temas, 0..temas)),
            ("Vídeo no fundo", faixa(Temas, temas..temas + 2)),
            ("Abertura e sons do tema", faixa(Temas, temas + 2..ate(Temas))),
        ],
        Qual::Som => vec![("Som", de(Som, &[1, 0])), ("Animações", de(Som, &[2, 3]))],
        Qual::Notificacoes => vec![("", faixa(Notificacoes, 0..ate(Notificacoes)))],
        Qual::Ligar => vec![("Ao ligar o PC", de(Sistema, &[3, 4])), ("Agora", da_tranca(ui, Energia, 0)), ("Sono, botões e tampa", da_tranca(ui, Energia, 1))],
        Qual::Bloqueio => vec![("Bloquear", da_tranca(ui, Bloqueio, 0)), ("Como entrar", da_tranca(ui, Bloqueio, 1)), ("Aparência", da_tranca(ui, Bloqueio, 2))],
        Qual::Seguranca => vec![("Proteções", de(Seguranca, &[0, 1, 2])), ("Cracks de hypervisor", de(Seguranca, &[3, 4]))],
        Qual::Sistema => vec![
            ("Console", de(Sistema, &[1, 5])),
            ("Voltar ao recomendado", de(Sistema, &[lista::SISTEMA_REDEFINIR])),
            ("Problemas", de(Sistema, &[0])),
            ("Sair", de(Sistema, &[2])),
        ],
    };
    v.retain(|b| !b.1.is_empty());
    v
}

pub fn linhas(pagina: usize, ui: &UiState) -> Vec<Linha> {
    blocos(pagina, ui).into_iter().flat_map(|b| b.1).collect()
}

/// A página e a linha dela em foco. A seção e a linha são do laço, que as troca por fora (um aviso que leva a
/// Fontes, um crack que leva a Segurança): se a página guardada não as tem, vale a que tem.
pub fn lugar(ui: &UiState) -> (usize, usize) {
    let foco = (Secao::ALL[ui.settings_section.min(Secao::ALL.len() - 1)], ui.settings_action);
    let em = |p: usize| linhas(p, ui).iter().position(|l| *l == foco).map(|i| (p, i));
    if let Some(achou) = ui.ajustes_pagina.filter(|p| *p < PAGINAS.len()).and_then(em) {
        return achou;
    }
    (0..PAGINAS.len()).find_map(em)
        .or_else(|| (0..PAGINAS.len()).find_map(|p| linhas(p, ui).iter().position(|l| l.0 == foco.0).map(|i| (p, i))))
        .unwrap_or((0, 0))
}

/// Leva o foco a uma linha de uma página, e desarma o que esperava o segundo aperto.
pub fn ir(ui: &mut UiState, pagina: usize, linha: usize) {
    let pagina = pagina.min(PAGINAS.len() - 1);
    let v = linhas(pagina, ui);
    let Some(&(secao, acao)) = v.get(linha.min(v.len().saturating_sub(1))) else { return };
    let numero = Secao::ALL.iter().position(|s| *s == secao).unwrap_or(0);
    if (ui.settings_section, ui.settings_action) != (numero, acao) {
        ui.source_remove_armed.clear();
        ui.seguranca_armada = None;
    }
    (ui.ajustes_pagina, ui.settings_section, ui.settings_action) = (Some(pagina), numero, acao);
}

/// Subir e descer andam na coluna à vista; escolher uma página não executa a primeira opção dela.
#[allow(clippy::too_many_arguments)]
pub fn navegar(ui: &mut UiState, cima: u32, baixo: u32, esquerda: u32, direita: u32, aceita: bool, anterior: bool, proxima: bool) -> Option<usize> {
    let (pagina, linha) = lugar(ui);
    // A linha pode ter sumido (uma tela que saiu, uma conta removida): o foco vai para a que está desenhada.
    ir(ui, pagina, linha);
    if anterior || proxima {
        let n = PAGINAS.len();
        ir(ui, (pagina + if proxima { 1 } else { n - 1 }) % n, 0);
        return None;
    }
    if ui.settings_focus == Focus::Categories {
        let nova = pagina.saturating_add(baixo as usize).saturating_sub(cima as usize).min(PAGINAS.len() - 1);
        if nova != pagina { ir(ui, nova, 0); }
        if direita > 0 || aceita { ui.settings_focus = Focus::Actions; }
        return None;
    }
    // Notificações é uma vitrine em colunas, e não uma lista.
    if PAGINAS[pagina].qual == Qual::Notificacoes {
        match crate::galeria_avisos::navegar(linha, cima, baixo, esquerda, direita) {
            Some(i) => ir(ui, pagina, i),
            None => { ui.settings_focus = Focus::Categories; return None; }
        }
        return aceita.then_some(ui.settings_action);
    }
    if esquerda > 0 {
        ui.settings_focus = Focus::Categories;
        return None;
    }
    let ultima = linhas(pagina, ui).len().saturating_sub(1);
    let nova = linha.saturating_add(baixo as usize).saturating_sub(cima as usize).min(ultima);
    if nova != linha { ir(ui, pagina, nova); }
    aceita.then_some(ui.settings_action)
}

/// O que a página diz no alto quando ela não é de uma seção só; senão, a seção de quem é o estado.
pub fn estado(ui: &UiState, pagina: usize) -> Result<(&'static str, &'static str), Secao> {
    Err(match PAGINAS[pagina].qual {
        Qual::Jogos => return Ok(("Tela cheia, launchers e quick resume", "O que o Matrix faz entre o Jogar e o jogo na tela.")),
        Qual::Atalhos => return Ok(("Os atalhos do Matrix no lugar dos do Windows", "Cada um liga sozinho. Desligado, o atalho continua sendo o do Windows.")),
        Qual::Barra => return Ok(("O que aparece fora dos jogos", "A barra, a área de trabalho e as janelas do Matrix no lugar das do Windows.")),
        Qual::Steam if ui.steam_conta.is_empty() => return Ok(("Conta não conectada", "Entre para ver os seus jogos na aba Steam.")),
        Qual::Steam => return Ok(("Conta conectada", "Seus jogos aparecem na aba Steam.")),
        // O código para digitar no celular não pode sair da vista; fora isso, o estado é o do bloco em foco.
        Qual::Baixar if !ui.device_code.is_empty() => Secao::Debrid,
        Qual::Baixar if ui.settings_focus == Focus::Actions => Secao::ALL[ui.settings_section.min(Secao::ALL.len() - 1)],
        _ => PAGINAS[pagina].secao,
    })
}

/// O recado de agora: o da seção em foco e, sem ele, o da página.
pub fn recado(ui: &UiState, pagina: usize) -> &str {
    let foco = Secao::ALL[ui.settings_section.min(Secao::ALL.len() - 1)];
    match lista::recado(foco, ui) { "" => lista::recado(PAGINAS[pagina].secao, ui), r => r }
}

/// Onde cada linha e cada título ficam, na régua de 1600×900, a partir do alto da lista.
pub struct Mapa {
    pub linhas: Vec<Linha>,
    pub y: Vec<f32>,
    pub titulos: Vec<(f32, &'static str)>,
    pub alto: f32,
}

/// O passo das linhas, o do título de um bloco e a altura da lista à vista.
pub const PASSO: f32 = 92.0;
pub const TITULO: f32 = 44.0;
pub const VISTA: f32 = 460.0;

pub fn mapa(pagina: usize, ui: &UiState) -> Mapa {
    let mut m = Mapa { linhas: Vec::new(), y: Vec::new(), titulos: Vec::new(), alto: 0.0 };
    for (titulo, linhas) in blocos(pagina, ui) {
        if !titulo.is_empty() {
            m.titulos.push((m.alto, titulo));
            m.alto += TITULO;
        }
        for l in linhas {
            m.linhas.push(l);
            m.y.push(m.alto);
            m.alto += PASSO;
        }
    }
    m
}

impl Mapa {
    /// Entre duas linhas, para a chapa que desliza.
    pub fn em(&self, linha: f32) -> f32 {
        let ultima = self.y.len().saturating_sub(1);
        let (a, b) = ((linha.max(0.0) as usize).min(ultima), (linha.max(0.0).ceil() as usize).min(ultima));
        let y = |i: usize| self.y.get(i).copied().unwrap_or(0.0);
        y(a) + (y(b) - y(a)) * linha.max(0.0).fract()
    }
    /// Quanto a lista rola: a linha em foco perto do meio, com o que vem antes e depois dela à vista. Para sempre no
    /// começo de uma linha ou de um título: nenhuma opção fica cortada no alto.
    pub fn rolagem(&self, linha: usize) -> f32 {
        let fim = (self.alto - VISTA).max(0.0);
        let meio = self.em(linha as f32) + (PASSO - VISTA) * 0.5;
        let comecos = || self.y.iter().copied().chain(self.titulos.iter().map(|t| t.0)).chain([0.0]);
        if meio >= fim { comecos().filter(|y| *y >= fim).fold(f32::MAX, f32::min).min(self.alto) } else { comecos().filter(|y| *y <= meio).fold(0.0, f32::max) }
    }
}

/// O que a animação segue: a página, a linha em foco, a rolagem (em linhas), quantas linhas há, e as primeiras chaves.
pub struct Alvos { pub pagina: usize, pub linha: usize, pub rolagem: f32, pub total: usize, pub chaves: [f32; 4] }

pub fn alvos(ui: &UiState) -> Alvos {
    let (pagina, linha) = lugar(ui);
    let m = mapa(pagina, ui);
    let rolagem = if PAGINAS[pagina].qual == Qual::Notificacoes { crate::galeria_avisos::rolagem(linha) as f32 } else { m.rolagem(linha) / PASSO };
    let mut chaves = [0.0; 4];
    for (c, l) in chaves.iter_mut().zip(&m.linhas) {
        *c = lista::switch_state(ui, Secao::ALL.iter().position(|s| *s == l.0).unwrap_or(0), l.1);
    }
    Alvos { pagina, linha, rolagem, total: m.linhas.len(), chaves }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cheio() -> UiState {
        use crate::monitors::Monitor;
        let tela = |id: &str| Monitor { id: id.into(), name: id.into(), rect: windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, ..Default::default() };
        let mut ui = UiState { monitors: vec![tela("A"), tela("B")], loja_contas: vec!["um".into()], xbox_contas: vec!["dois".into(), "tres".into()], ..Default::default() };
        ui.sources = (0..3).map(|i| crate::layout::SourceRow { url: format!("https://exemplo.org/{i}.json"), ..Default::default() }).collect();
        ui.aparelhos = vec![crate::aparelhos::Aparelho { id: "k".into(), nome: "k".into(), tipo: crate::aparelhos::Tipo::Teclado }];
        ui
    }

    /// Arrumar não pode sumir com nada: toda opção de toda seção está numa página, e numa só.
    #[test]
    fn toda_opcao_esta_em_uma_pagina_e_em_uma_so() {
        for ui in [UiState::default(), cheio()] {
            let mut postas: Vec<Linha> = (0..PAGINAS.len()).flat_map(|p| linhas(p, &ui)).collect();
            let total = postas.len();
            for s in Secao::ALL {
                for i in 0..lista::action_count(s, &ui) {
                    assert_eq!(postas.iter().filter(|l| **l == (s, i)).count(), 1, "{s:?} {i}");
                }
            }
            postas.sort_by_key(|l| (Secao::ALL.iter().position(|s| *s == l.0), l.1));
            postas.dedup();
            assert_eq!(postas.len(), total);
            assert_eq!(total, Secao::ALL.iter().map(|s| lista::action_count(*s, &ui)).sum::<usize>(), "nenhuma linha que não existe");
        }
    }

    #[test]
    fn o_controle_chega_a_toda_opcao_e_o_a_aciona_a_que_esta_acesa() {
        let mut ui = cheio();
        ir(&mut ui, 0, 0);
        for p in 0..PAGINAS.len() {
            assert_eq!((lugar(&ui).0, ui.settings_focus), (p, Focus::Categories));
            assert_eq!(navegar(&mut ui, 0, 0, 0, 0, true, false, false), None, "entrar não aciona");
            if PAGINAS[p].qual != Qual::Notificacoes {
                for (i, l) in linhas(p, &ui).into_iter().enumerate() {
                    if i > 0 { navegar(&mut ui, 0, 1, 0, 0, false, false, false); }
                    assert_eq!(navegar(&mut ui, 0, 0, 0, 0, true, false, false), Some(l.1), "{:?} {i}", PAGINAS[p].qual);
                    assert_eq!(Secao::ALL[ui.settings_section], l.0);
                }
                navegar(&mut ui, 0, 1, 0, 0, false, false, false);
                assert_eq!(lugar(&ui), (p, linhas(p, &ui).len() - 1), "no fim, para");
            }
            navegar(&mut ui, 0, 0, 1, 0, false, false, false);
            navegar(&mut ui, 0, 1, 0, 0, false, false, false);
        }
        navegar(&mut ui, 0, 0, 0, 0, false, false, true);
        assert_eq!(lugar(&ui), (0, 0), "RB dá a volta");
        navegar(&mut ui, 0, 0, 0, 0, false, true, false);
        assert_eq!(lugar(&ui), (PAGINAS.len() - 1, 0));
    }

    /// Um aviso que leva a uma seção por fora abre a página que a tem.
    #[test]
    fn quem_abre_uma_secao_por_fora_cai_na_pagina_dela() {
        let mut ui = cheio();
        ir(&mut ui, 0, 0);
        let numero = |s| Secao::ALL.iter().position(|x| *x == s).unwrap();
        for (s, i, qual) in [(Secao::Fontes, 0, Qual::Baixar), (Secao::Seguranca, 3, Qual::Seguranca), (Secao::Xbox, 0, Qual::Xbox), (Secao::Energia, 0, Qual::Ligar)] {
            (ui.settings_section, ui.settings_action) = (numero(s), i);
            let (p, l) = lugar(&ui);
            assert_eq!((PAGINAS[p].qual, linhas(p, &ui)[l]), (qual, (s, i)));
        }
        // A conta em foco foi removida: o foco cai numa linha que existe, e o A não aciona a que sumiu.
        (ui.settings_section, ui.settings_action, ui.settings_focus) = (numero(Secao::Xbox), 99, Focus::Actions);
        let i = navegar(&mut ui, 0, 0, 0, 0, true, false, false).unwrap();
        assert!(i < lista::action_count(Secao::Xbox, &ui));
    }

    #[test]
    fn a_linha_em_foco_fica_inteira_a_vista() {
        let ui = cheio();
        for p in 0..PAGINAS.len() {
            let m = mapa(p, &ui);
            for i in 0..m.linhas.len() {
                let y = m.y[i] - m.rolagem(i);
                assert!(y >= 0.0 && y + 80.0 <= VISTA, "{:?} {i}: {y}", PAGINAS[p].qual);
                let topo = m.rolagem(i);
                assert!(topo == 0.0 || m.y.contains(&topo) || m.titulos.iter().any(|t| t.0 == topo), "{:?} {i}: cortada no alto", PAGINAS[p].qual);
                assert!(i == 0 || topo >= m.rolagem(i - 1), "{:?} {i}: descer não rola para cima", PAGINAS[p].qual);
            }
            assert_eq!(m.rolagem(0), 0.0, "o título do primeiro bloco aparece ao abrir");
        }
    }
}
