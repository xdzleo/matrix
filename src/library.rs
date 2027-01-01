//! A biblioteca de jogos, em arrays paralelos.
//!
//! POR QUE NÃO UM VETOR DE STRUCTS: montar a tela lê, para cada cartão visível,
//! o título, o subtítulo e as horas — e ignora o resto. Num vetor de structs,
//! cada cartão traz para o cache o registro inteiro, incluindo os campos que
//! não serão lidos. Em arrays paralelos, uma linha de cache de títulos é só
//! título, e cabem dezenas dela. Com centenas de cartões por tela, é a
//! diferença entre percorrer a biblioteca inteira uma vez ou várias.
//!
//! O texto é o caso chato: `String` é ponteiro, e um array de ponteiros
//! devolve o problema pelo outro lado. Por isso os nomes vivem num único
//! `String` corrido e o array guarda só o intervalo de bytes de cada um —
//! um `u32` de início e um de fim. Percorrer é sequencial de novo.

use std::ops::Range;

/// De onde o título veio. O Omakade mostra isso no subtítulo do cartão.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Xbox,
    Steam,
    Local,
    Classics,
    /// Titulo de uma fonte de catalogo: ainda nao esta instalado, esta
    /// disponivel para baixar.
    Catalogue,
    /// Port por recompilação (aba Recomp), já construído a partir da cópia da pessoa.
    Recomp,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Xbox => "Xbox",
            Source::Steam => "Steam",
            Source::Local => "Local",
            Source::Classics => "Clássicos",
            Source::Recomp => "Recomp",
            Source::Catalogue => "Catálogo",
        }
    }
}

/// O estado de conclusão que o Omakade mostra na pílula do canto da capa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    None,
    Backlog,
    Playing,
    Completed,
    Abandoned,
}

impl Completion {
    pub fn label(self) -> &'static str {
        match self {
            Completion::None => "",
            Completion::Backlog => "BACKLOG",
            Completion::Playing => "PLAYING",
            Completion::Completed => "COMPLETED",
            Completion::Abandoned => "ABANDONED",
        }
    }
}

/// Arrays paralelos: o índice `i` é o mesmo jogo em todos eles.
#[derive(Default)]
pub struct Library {
    /// Todos os nomes concatenados. Nunca é lido inteiro; serve de lastro para
    /// os intervalos abaixo.
    names: String,
    title_span: Vec<(u32, u32)>,

    pub source: Vec<Source>,
    pub minutes: Vec<u32>,
    pub last_played: Vec<u64>,
    pub favorite: Vec<bool>,
    pub completion: Vec<Completion>,
    /// Conquistas desbloqueadas e totais. Zero em ambos quando o título não
    /// tem conquistas conhecidas — o cartão então não desenha a barra.
    pub unlocked: Vec<u16>,
    pub total: Vec<u16>,
    /// `titleId` do Xbox, quando existe. É a chave de tudo do lado do Xbox:
    /// conquistas, presença e estatísticas.
    pub title_id: Vec<u64>,
    /// Fatia do vetor de capas, ou -1 quando a arte ainda não chegou. Guardado
    /// como inteiro com sinal e não como opção para caber no mesmo percurso
    /// sequencial dos outros arrays.
    pub cover: Vec<i32>,
    /// Endereços de arte, concatenados, com um intervalo por jogo.
    ///
    /// Mesma técnica dos nomes, e pelo mesmo motivo: um vetor de `String` seria
    /// um vetor de ponteiros, e percorrer viraria um salto por entrada. Aqui a
    /// chave é o endereço da arte, que é o que o cache usa — guardá-la junto do
    /// jogo evita ter que reencontrar de qual lista ele veio.
    cover_keys: String,
    cover_span: Vec<(u32, u32)>,
    /// Alvos da acao principal, no mesmo esquema dos nomes.
    target_keys: String,
    target_span: Vec<(u32, u32)>,
    /// Percentual de download deste titulo, 0 a 100. `SEM_DOWNLOAD` quando nao
    /// ha download nenhum.
    ///
    /// UM ARRAY PARALELO E NAO UM `Option` NO CARTAO: o desenho percorre estes
    /// vetores em sequencia, e um `Option<f32>` por jogo seria um salto por
    /// entrada num laco que hoje e linear. `u8` porque a barra do cartao tem
    /// poucos pixels de largura — nenhuma casa decimal apareceria.
    pub baixando: Vec<u8>,
    /// O console do jogo ("PlayStation 2", "Nintendo Switch"), vazio nos de PC. É o que
    /// manda o jogo do catálogo para a aba Clássicos e o que o filtro de console dela lê.
    pub plataforma: Vec<&'static str>,
    /// O jogo na Steam (zero: não sei). É por ele que as listas (`listas.rs`) acham o jogo.
    pub appid: Vec<u32>,
    /// Quanto o jogo vale na ordem escolhida para o Catálogo, e o número que a capa mostra
    /// nela (a nota). Calculados em `ordenar_catalogo`, uma vez por troca.
    pub peso: Vec<u32>,
    pub selo: Vec<u8>,
    /// O lugar na ordem do catálogo de onde veio (ver `dar_postos`).
    posto: Vec<u32>,
    /// A conta da chave do nome no cartão de console do catálogo (ver `dar_chaves`); zero é não sei.
    solta: Vec<u32>,
    /// Os outros nomes de um jogo, um por linha, só de quem tem ("Biohazard 4" no "Resident Evil
    /// 4"): (posição, nomes), em ordem de posição. São poucos, e um intervalo por jogo pesaria em todos.
    outros: Vec<(u32, Box<str>)>,
    /// Os do catálogo que a pessoa já tem nos Clássicos, em ordem (ver `ja_nos_classicos`).
    repetidos: std::sync::OnceLock<Vec<(u32, u32)>>,
}

/// O nome reduzido a um número, só com letras e algarismos, sem caixa: "Sekiro™: Shadows Die
/// Twice" e "Sekiro Shadows Die Twice" dão o mesmo. `None` quando não sobra nada.
fn so_as_letras(nome: &str) -> Option<u64> {
    let mut soma = 0xcbf2_9ce4_8422_2325u64;
    let mut letras = 0;
    for c in nome.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase) {
        soma = (soma ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
        letras += 1;
    }
    (letras > 0).then_some(soma)
}

/// O nome do console a partir do código que a fonte do catálogo usa ("ns", "ps2",
/// "x360", "Sega Mega Drive/Genesis"…). Vazio para PC. Os nomes são os mesmos dos
/// emuladores (`emulators::System::label`), para o jogo baixado e o instalado caírem no
/// mesmo filtro.
pub fn console_do_codigo(codigo: &str) -> &'static str {
    let c = codigo.trim().to_ascii_lowercase();
    match c.as_str() {
        "" | "pc" | "windows" => "",
        "ns" | "switch" => "Nintendo Switch",
        "ns2" | "switch2" => "Nintendo Switch 2",
        "ps1" | "psx" => "PlayStation",
        "ps2" => "PlayStation 2",
        "ps3" => "PlayStation 3",
        "ps4" => "PlayStation 4",
        "ps5" => "PlayStation 5",
        // "psx_psp" é o jogo de PS1 empacotado para o PSP: o disco é de PS1, e é o emulador dele que abre.
        "psx_psp" => "PlayStation",
        "psp" => "PSP",
        "psv" | "vita" => "PS Vita",
        "x360" | "xbox360" | "xbox 360" => "Xbox 360",
        "xbox" => "Xbox",
        "xone" | "xbo" => "Xbox One",
        "wii" => "Wii",
        "wiiu" => "Wii U",
        "gc" | "ngc" | "gamecube" => "GameCube",
        "nds" => "Nintendo DS",
        "3ds" | "n3ds" => "Nintendo 3DS",
        "dc" | "dreamcast" => "Dreamcast",
        "n64" => "Nintendo 64",
        "snes" => "Super Nintendo",
        "nes" => "NES",
        "gba" => "Game Boy Advance",
        // Cada um no seu, como nos emuladores: o instalado de Game Boy Color ficava num
        // filtro, e o mesmo jogo nas fontes, no do Game Boy.
        "gb/gbc" | "gb" => "Game Boy",
        "gbc" => "Game Boy Color",
        "3do" | "3do m2" => "3DO",
        "mame" | "arcade" | "hyperspin" => "Arcade",
        "sega mega drive/genesis" | "genesis" | "megadrive" | "md" => "Mega Drive",
        "sega saturn" | "saturn" => "Sega Saturn",
        "sega cd/mega cd" | "sega cd" => "Sega CD",
        "sega game gear" => "Game Gear",
        "sega master system" => "Master System",
        "sega sg-1000" => "SG-1000",
        "atari 2600" => "Atari 2600",
        "atari jaguar" => "Atari Jaguar",
        "turbografx" | "nec pce" => "PC Engine",
        "nec pc engine cd-turbografx-cd" | "nec pc engine cd" => "PC Engine CD",
        "fds" => "Famicom Disk System",
        "nintendo virtual boy" => "Virtual Boy",
        "mattel intellivision" => "Intellivision",
        "bandai wonderswan/wonderswan color" => "WonderSwan",
        "snk neo geo pocket/neo geo pocket color" => "Neo Geo Pocket",
        "apple bandai pippin" => "Bandai Pippin",
        // O nome por extenso de um console que tem emulador aqui ("Atari Lynx", "ColecoVision"), e os
        // que não têm: em "Outros consoles", a coletânea de cada um era uma cópia igual da outra.
        _ => crate::emulators::System::ALL.iter().map(|s| s.label()).chain(SEM_EMULADOR).find(|nome| nome.eq_ignore_ascii_case(&c)).unwrap_or("Outros consoles"),
    }
}
/// Os consoles que só as fontes têm, com o nome que elas dão.
const SEM_EMULADOR: [&str; 24] = ["Action Max", "Amstrad GX4000", "Atari 5200", "Atari Jaguar CD", "Bandai Pippin", "Bandai Playdia", "Casio Loopy", "Commodore Amiga CD32",
    "Emerson Arcadia 2001", "Fairchild Channel F", "Funtech Super A'Can", "GP32", "Magnavox Odyssey2", "NEC PC-FX", "Nuon", "Philips CD-I", "Sega Pico", "SNK Neo Geo CD",
    "Tandy Memorex VIS", "Tiger Game.com", "Tiger Gizmondo", "Watara Supervision", "Vectrex", "Neo Geo"];

/// Console de agora: o jogo de mesmo nome na Steam é o mesmo jogo, e a arte em pé da loja
/// serve. Nos de antes não: o "God of War" do PS2 não é o de 2018, e o "Dead Space" do PS3
/// não é o refeito em 2023.
pub fn console_de_agora(console: &str) -> bool {
    matches!(console, "PlayStation 4" | "PlayStation 5" | "Nintendo Switch" | "Nintendo Switch 2" | "Xbox One")
}

/// Nao ha download deste titulo. Escolhido fora da faixa 0..=100 de propósito:
/// zero seria "baixando, 0%", que e um estado de verdade e diferente.
pub const SEM_DOWNLOAD: u8 = 255;
/// Nunca zero, que quer dizer "não sei". Duas chaves com a mesma conta só custam uma comparação a mais.
fn conta_da_chave(solta: &str) -> u32 { (crate::mapa_junto::conta(solta.as_bytes()) as u32).max(1) }

/// Não veio de um catálogo ordenado (ver `Library::dar_postos`).
const SEM_POSTO: u32 = u32::MAX;
/// Jogo da conta Microsoft que já está no disco (`xbox_loja`): o botão vira Jogar. Fica
/// fora de 0..=100, então nada o desenha como progresso.
pub const INSTALADO: u8 = 254;

impl Library {
    /// Copia um registro preservando favoritos, alvos e estado local.
    /// Usado somente ao atualizar a biblioteca, nunca por quadro.
    pub fn copy_entry(&self, i: usize, out: &mut Library) {
        let n = out.push(self.title(i), self.source[i], self.minutes[i], self.title_id[i]);
        out.last_played[n]=self.last_played[i];
        out.favorite[n] = self.favorite[i];
        out.completion[n] = self.completion[i];
        out.unlocked[n] = self.unlocked[i]; out.total[n] = self.total[i];
        out.cover[n] = self.cover[i]; out.baixando[n] = self.baixando[i];
        out.set_cover_key(n, self.cover_key(i)); out.set_target(n, self.target(i));
        out.plataforma[n] = self.plataforma[i];
        out.appid[n] = self.appid[i]; out.peso[n] = self.peso[i]; out.selo[n] = self.selo[i];
        out.posto[n] = self.posto[i]; out.solta[n] = self.solta[i];
        let outros = self.outros_nomes(i);
        if !outros.is_empty() { out.por_outros_nomes(n, outros); }
    }
    pub fn len(&self) -> usize {
        self.title_span.len()
    }

    pub fn is_empty(&self) -> bool {
        self.title_span.is_empty()
    }

    pub fn clear(&mut self) {
        self.names.clear();
        self.title_span.clear();
        self.source.clear();
        self.minutes.clear();
        self.last_played.clear();
        self.favorite.clear();
        self.completion.clear();
        self.unlocked.clear();
        self.total.clear();
        self.title_id.clear();
        self.cover.clear();
        self.cover_keys.clear();
        self.cover_span.clear();
        self.target_keys.clear();
        self.target_span.clear();
        self.baixando.clear();
        self.plataforma.clear();
        self.appid.clear();
        self.peso.clear();
        self.selo.clear();
        self.posto.clear();
        self.solta.clear();
        self.outros.clear();
        self.repetidos.take();
    }

    pub fn push(&mut self, title: &str, source: Source, minutes: u32, title_id: u64) -> usize {
        let start = self.names.len() as u32;
        self.names.push_str(title);
        let end = self.names.len() as u32;

        self.title_span.push((start, end));
        self.source.push(source);
        self.minutes.push(minutes);
        self.last_played.push(0);
        self.favorite.push(false);
        self.completion.push(Completion::None);
        self.unlocked.push(0);
        self.total.push(0);
        self.title_id.push(title_id);
        self.cover.push(-1);
        self.cover_span.push((0, 0));
        self.target_span.push((0, 0));
        self.baixando.push(SEM_DOWNLOAD);
        self.plataforma.push("");
        self.appid.push(if source == Source::Steam { title_id as u32 } else { 0 });
        self.peso.push(0);
        self.selo.push(0);
        self.posto.push(SEM_POSTO);
        self.solta.push(0);
        self.repetidos.take();

        self.title_span.len() - 1
    }

    pub fn title(&self, index: usize) -> &str {
        let (start, end) = self.title_span[index];
        &self.names[start as usize..end as usize]
    }

    /// Os outros nomes do jogo, um por linha. Entram na ordem das posições.
    pub fn por_outros_nomes(&mut self, i: usize, nomes: &str) {
        debug_assert!(self.outros.last().is_none_or(|u| (u.0 as usize) < i));
        self.outros.push((i as u32, nomes.into()));
    }
    pub fn outros_nomes(&self, i: usize) -> &str {
        self.outros.binary_search_by_key(&(i as u32), |o| o.0).map_or("", |n| &self.outros[n].1)
    }
    /// A busca acha o jogo por qualquer nome dele. `procura` vem em minúsculas ASCII.
    pub fn nome_tem(&self, i: usize, procura: &str) -> bool {
        self.title(i).to_ascii_lowercase().contains(procura) || self.outros_nomes(i).to_ascii_lowercase().contains(procura)
    }
    /// Este é um dos nomes do jogo?
    pub fn se_chama(&self, i: usize, nome: &str) -> bool {
        self.title(i).eq_ignore_ascii_case(nome) || self.outros_nomes(i).lines().any(|n| n.eq_ignore_ascii_case(nome))
    }

    /// De onde o jogo é, para quem olha: o console dele, ou a loja. Um clássico das fontes dizia
    /// "Catálogo", e o mesmo jogo de dois consoles ficava igual.
    pub fn origem(&self, i: usize) -> &'static str {
        if self.plataforma[i].is_empty() { self.source[i].label() } else { self.plataforma[i] }
    }

    /// Os cartões do catálogo de jogos que a pessoa já tem nos Clássicos: (o do catálogo, o dela).
    /// Os dois juntos eram o mesmo jogo duas vezes, com a mesma capa. Cada jogo dela tira da lista
    /// UM cartão, o de `no_catalogo`: é por ele que se chega às versões das fontes.
    pub fn ja_nos_classicos(&self) -> &[(u32, u32)] {
        self.repetidos.get_or_init(|| {
            use crate::steam::{chave_de_console, chave_solta, nome_de_console};
            /// Um jogo dela: a chave exata, os lugares de cada cópia e o cartão que casou.
            struct Meu { exata: String, copias: Vec<u32>, cartao: Option<(bool, u32)>, soltos: u32 }
            let mut meus: std::collections::HashMap<(&str, String), Vec<Meu>> = Default::default();
            // A primeira letra de cada um, por console: quase todo o catálogo para aqui, sem montar chave.
            let mut letras: std::collections::HashSet<(&str, char)> = Default::default();
            for i in (0..self.len()).filter(|&i| self.source[i] == Source::Classics && !self.plataforma[i].is_empty()) {
                // O baixado pela Vitrine sabe o nome do cartão de onde veio; o do arquivo pode ser outro.
                let nome = nome_de_console(self.outros_nomes(i).lines().next().unwrap_or(self.title(i)));
                let (solta, exata) = (chave_solta(&nome), chave_de_console(&nome));
                let Some(letra) = solta.chars().next() else { continue };
                letras.insert((self.plataforma[i], letra));
                let deles = meus.entry((self.plataforma[i], solta)).or_default();
                match deles.iter_mut().find(|m| m.exata == exata) {
                    Some(m) => m.copias.push(i as u32),
                    None => deles.push(Meu { exata, copias: vec![i as u32], cartao: None, soltos: 0 }),
                }
            }
            if meus.is_empty() { return Vec::new(); }
            let contas: std::collections::HashSet<u32> = meus.keys().map(|(_, solta)| conta_da_chave(solta)).collect();
            for i in (0..self.len()).filter(|&i| self.source[i] == Source::Catalogue && !self.plataforma[i].is_empty()) {
                let console = self.plataforma[i];
                // Nenhum jogo dela tem esta chave. O de mais de um nome segue adiante: a conta é só do primeiro.
                if self.solta[i] != 0 && !contas.contains(&self.solta[i]) && self.outros_nomes(i).is_empty() { continue; }
                for nome in std::iter::once(self.title(i)).chain(self.outros_nomes(i).lines()) {
                    // O artigo sai da chave: com ele na frente, a primeira letra não diz nada.
                    let artigo = ["the ", "a ", "an ", "and "].iter().any(|a| nome.get(..a.len()).is_some_and(|c| c.eq_ignore_ascii_case(a)));
                    let letra = nome.chars().find(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase());
                    // Romano na frente ("VI"), acento e outra escrita vão direto à chave.
                    let conta = artigo || !nome.is_ascii() || matches!(letra, None | Some('i' | 'v'));
                    if !conta && !letra.is_some_and(|l| letras.contains(&(console, l))) { continue; }
                    let Some(deles) = meus.get_mut(&(console, chave_solta(nome))) else { continue };
                    let exata = chave_de_console(nome);
                    for m in deles {
                        let igual = m.exata == exata;
                        match m.cartao {
                            // O mesmo cartão por outro nome dele.
                            Some((era, c)) if c == i as u32 => m.cartao = Some((era || igual, c)),
                            Some((true, _)) => {}
                            Some(_) if !igual => m.soltos += 1,
                            _ => { m.cartao = Some((igual, i as u32)); m.soltos += u32::from(!igual); }
                        }
                    }
                }
            }
            // Só parecidos, e mais de um (a edição comum e a completa): não se sabe qual é o dela.
            let mut pares: Vec<(u32, u32)> = meus.into_values().flatten()
                .filter_map(|m| m.cartao.filter(|c| c.0 || m.soltos == 1).map(|c| (c.1, m.copias)))
                .flat_map(|(cartao, copias)| copias.into_iter().map(move |meu| (cartao, meu))).collect();
            pares.sort_unstable();
            pares
        })
    }
    /// O cartão das fontes de um jogo que a pessoa tem nos Clássicos: é por ele que se baixa outra versão.
    pub fn no_catalogo(&self, meu: usize) -> Option<u32> {
        if self.source[meu] != Source::Classics { return None; }
        self.ja_nos_classicos().iter().find(|r| r.1 as usize == meu).map(|r| r.0)
    }
    /// Este cartão do catálogo fica fora da lista, porque o jogo já está nela?
    pub fn repetido(&self, i: usize) -> bool {
        self.source[i] == Source::Catalogue && self.ja_nos_classicos().binary_search_by_key(&(i as u32), |r| r.0).is_ok()
    }

    pub fn hours(&self, index: usize) -> u32 {
        self.minutes[index] / 60
    }

    /// Percentual de conquistas, que é o que a barrinha do cartão mostra.
    pub fn progress(&self, index: usize) -> f32 {
        let total = self.total[index];
        if total == 0 {
            return 0.0;
        }
        self.unlocked[index] as f32 / total as f32
    }

    /// Ordem alfabética por título, que é o `SORT: TITLE` padrão do Omakade.
    /// Devolve os índices em vez de reordenar os arrays: reordenar invalidaria
    /// qualquer coisa que aponte para uma posição, e a ordem é só de exibição.
    ///
    /// O CATÁLOGO JÁ SABE A ORDEM DELE (`posto`, dado por `catalogo_pronto::Peca`): a lista é refeita no meio do uso
    /// (um download que começa, a conta do Xbox), e ordenar cem mil nomes de novo custava quadros. Só os jogos da
    /// pessoa são ordenados, e cada um entra no lugar dele.
    pub fn sorted_by_title(&self) -> Vec<u32> {
        self.pelos_postos().unwrap_or_else(|| self.ordenar_tudo())
    }

    fn pelos_postos(&self) -> Option<Vec<u32>> {
        let maior = self.posto.iter().copied().filter(|&p| p != SEM_POSTO).max()? as usize;
        // Postos de uma lista muito maior que esta não compensam.
        if maior / 4 > self.len() { return None; }
        let mut do_catalogo = vec![SEM_POSTO; maior + 1];
        let mut outros = Vec::new();
        for (i, &p) in self.posto.iter().enumerate() {
            if p == SEM_POSTO { outros.push(i as u32); continue; }
            // Dois no mesmo posto: são de dois catálogos, e um não sabe do outro.
            if std::mem::replace(&mut do_catalogo[p as usize], i as u32) != SEM_POSTO { return None; }
        }
        do_catalogo.retain(|&i| i != SEM_POSTO);
        outros.sort_by_cached_key(|&i| self.title(i as usize).to_ascii_lowercase());
        let nome = |i: u32| self.title(i as usize).bytes().map(|b| b.to_ascii_lowercase());
        let (mut ordem, mut de) = (Vec::with_capacity(self.len()), 0);
        for o in outros {
            // No empate, o que está antes na lista: a ordenação é estável.
            let ate = de + do_catalogo[de..].partition_point(|&c| nome(c).cmp(nome(o)).then(c.cmp(&o)).is_lt());
            ordem.extend_from_slice(&do_catalogo[de..ate]);
            ordem.push(o);
            de = ate;
        }
        ordem.extend_from_slice(&do_catalogo[de..]);
        Some(ordem)
    }

    /// Diz a cada um o posto dele, para a ordem não ser refeita. `ordem`: a de `sorted_by_title`.
    pub fn dar_postos(&mut self, ordem: &[u32]) {
        for (p, &i) in ordem.iter().enumerate() { self.posto[i as usize] = p as u32; }
    }

    /// A chave do nome de cada cartão de console, em conta: quem compara os clássicos da pessoa com o catálogo
    /// (`ja_nos_classicos`, no laço da tela) só monta a chave de quem pode ser o mesmo jogo.
    pub fn dar_chaves(&mut self) {
        for i in (0..self.len()).filter(|&i| !self.plataforma[i].is_empty()) { self.solta[i] = conta_da_chave(&crate::steam::chave_solta(self.title(i))); }
    }

    pub(crate) fn ordenar_tudo(&self) -> Vec<u32> {
        let mut order: Vec<u32> = (0..self.len() as u32).collect();
        /* O NOME EM MINÚSCULAS É FEITO UMA VEZ POR JOGO, e não dentro da comparação. Lá
         * dentro eram duas cópias por comparação, e com o catálogo inteiro são dois milhões
         * de comparações. Medido com cem mil nomes: 692 ms antes, 69 agora (build de teste),
         * e a grade parava esse tempo toda vez que a lista era refeita (catálogo publicado,
         * download que começa ou termina, conta do Xbox). A ordem é a mesma, e continua
         * estável. */
        order.sort_by_cached_key(|&i| self.title(i as usize).to_ascii_lowercase());
        order
    }

    /// Põe os jogos de `outra` no fim desta, de uma vez.
    pub fn emendar(&mut self, outra: &Library) { self.emendar_faixa(outra, 0..outra.len()); }

    /// Copia para o fim de `para` os que ficam, na mesma ordem: o mesmo que `copy_entry` em cada um, mas os vizinhos
    /// vão juntos. Com o catálogo inteiro na lista, um por um custava uns 20 ms no meio do desenho.
    pub fn copiar_os(&self, para: &mut Library, fica: impl Fn(usize) -> bool) {
        para.reservar(self);
        let mut i = 0;
        while i < self.len() {
            let de = i;
            while i < self.len() && fica(i) { i += 1; }
            if i > de { para.emendar_faixa(self, de..i); }
            i += 1;
        }
    }

    /// Lugar para mais `outra` de uma vez: crescendo aos poucos, cada dobra copiava tudo de novo.
    fn reservar(&mut self, outra: &Library) {
        let n = outra.len();
        for (t, o) in [(&mut self.names, &outra.names), (&mut self.cover_keys, &outra.cover_keys), (&mut self.target_keys, &outra.target_keys)] { t.reserve(o.len() + 4096); }
        macro_rules! lugar { ($($v:ident)*) => { $(self.$v.reserve(n + 64);)* } }
        lugar!(title_span cover_span target_span source minutes last_played favorite completion unlocked total title_id cover baixando plataforma appid peso selo posto solta);
    }

    fn emendar_faixa(&mut self, outra: &Library, r: std::ops::Range<usize>) {
        /// Os textos que estão um atrás do outro vão num pedaço só.
        fn textos(de: &str, onde: &[(u32, u32)], para: &mut String, aonde: &mut Vec<(u32, u32)>) {
            let mut i = 0;
            while i < onde.len() {
                let (inicio, base) = (onde[i].0, para.len() as u32);
                let (mut fim, mut j) = (inicio, i);
                while j < onde.len() && (onde[j].0 == fim || onde[j].0 == onde[j].1) {
                    let (a, b) = onde[j];
                    aonde.push(if a == b { (0, 0) } else { (a - inicio + base, b - inicio + base) });
                    if a != b { fim = b; }
                    j += 1;
                }
                para.push_str(&de[inicio as usize..fim as usize]);
                i = j;
            }
        }
        let base = self.title_span.len();
        textos(&outra.names, &outra.title_span[r.clone()], &mut self.names, &mut self.title_span);
        textos(&outra.cover_keys, &outra.cover_span[r.clone()], &mut self.cover_keys, &mut self.cover_span);
        textos(&outra.target_keys, &outra.target_span[r.clone()], &mut self.target_keys, &mut self.target_span);
        self.source.extend_from_slice(&outra.source[r.clone()]);
        self.minutes.extend_from_slice(&outra.minutes[r.clone()]);
        self.last_played.extend_from_slice(&outra.last_played[r.clone()]);
        self.favorite.extend_from_slice(&outra.favorite[r.clone()]);
        self.completion.extend_from_slice(&outra.completion[r.clone()]);
        self.unlocked.extend_from_slice(&outra.unlocked[r.clone()]);
        self.total.extend_from_slice(&outra.total[r.clone()]);
        self.title_id.extend_from_slice(&outra.title_id[r.clone()]);
        self.cover.extend_from_slice(&outra.cover[r.clone()]);
        self.baixando.extend_from_slice(&outra.baixando[r.clone()]);
        self.plataforma.extend_from_slice(&outra.plataforma[r.clone()]);
        self.appid.extend_from_slice(&outra.appid[r.clone()]);
        self.peso.extend_from_slice(&outra.peso[r.clone()]);
        self.selo.extend_from_slice(&outra.selo[r.clone()]);
        self.posto.extend_from_slice(&outra.posto[r.clone()]);
        self.solta.extend_from_slice(&outra.solta[r.clone()]);
        let os = outra.outros.partition_point(|o| (o.0 as usize) < r.start)..outra.outros.partition_point(|o| (o.0 as usize) < r.end);
        self.outros.extend(outra.outros[os].iter().map(|(i, nomes)| ((*i as usize - r.start + base) as u32, nomes.clone())));
        self.repetidos.take();
    }

    /// `sorted_by_title` depois de um `emendar` em `base`, com a ordem dos emendados já
    /// pronta: ordena só os de antes e intercala os dois.
    pub fn ordem_emendada(&self, base: usize, emendados: &[u32]) -> Vec<u32> {
        let nome = |i: u32| self.title(i as usize).bytes().map(|b| b.to_ascii_lowercase());
        let mut antes: Vec<u32> = (0..base as u32).collect();
        antes.sort_by_cached_key(|&i| self.title(i as usize).to_ascii_lowercase());
        let mut ordem = Vec::with_capacity(base + emendados.len());
        let mut resto = antes.into_iter().peekable();
        for i in emendados.iter().map(|i| i + base as u32) {
            // No empate, o de antes primeiro: a ordenação é estável.
            while let Some(a) = resto.next_if(|&a| nome(a).le(nome(i))) { ordem.push(a); }
            ordem.push(i);
        }
        ordem.extend(resto);
        ordem
    }

    /// Índices que sobrevivem ao texto da busca, ao modo e à fonte escolhida.
    pub fn filtered(
        &self,
        order: &[u32],
        query: &str,
        mode: Mode,
        source: Option<Source>,
        console: Option<&str>,
    ) -> Vec<u32> {
        let needle = query.trim().to_ascii_lowercase();
        let mut visible: Vec<_> = order
            .iter()
            .copied()
            .filter(|&i| {
                let i = i as usize;
                let by_mode = match mode {
                    Mode::All => true,
                    Mode::Favorites => self.favorite[i],
                    Mode::Recent => self.last_played[i] > 0 || self.minutes[i] > 0,
                    Mode::Installed => self.instalado(i),
                };
                let by_text = needle.is_empty()
                    || self.nome_tem(i, &needle);
                /* A biblioteca reúne instalações; o catálogo só entra na sua aba. O JOGO DE
                 * CONSOLE DAS FONTES vai para os Clássicos, junto dos de emulador: o Catálogo
                 * fica com os de PC. O que saiu para os dois tem um cartão em cada um, com a
                 * capa e as opções de download daquela versão (ver `sources::group_by_game`). */
                let console_do_jogo = self.plataforma[i];
                let by_source = match source {
                    None => self.source[i] != Source::Catalogue,
                    Some(Source::Classics) => self.source[i] == Source::Classics || (self.source[i] == Source::Catalogue && !console_do_jogo.is_empty() && !self.repetido(i)),
                    Some(Source::Catalogue) => self.source[i] == Source::Catalogue && console_do_jogo.is_empty(),
                    Some(wanted) => self.source[i] == wanted,
                };
                let by_console = console.is_none_or(|c| console_do_jogo == c);
                by_mode && by_text && by_source && by_console
            })
            .collect();
        // O Catálogo sai na ordem escolhida. A ordenação é estável: quem empata (e quem não
        // tem o dado) continua em ordem alfabética.
        if source == Some(Source::Catalogue) { visible.sort_by_key(|&i| std::cmp::Reverse(self.peso[i as usize])); }
        if mode==Mode::Recent{visible.sort_by_key(|&i|std::cmp::Reverse(self.last_played[i as usize]));}
        visible
    }

    /// O jogo está no disco e abre? Steam instalada, jogo da conta Microsoft baixado,
    /// aplicativo Xbox instalado, executável local (não o instalador de um repack) e clássicos.
    /// Quanto do jogo já veio, enquanto ele baixa.
    pub fn vindo(&self, i: usize) -> Option<u8> {
        self.baixando.get(i).copied().filter(|&p| p <= 100)
    }
    pub fn instalado(&self, i: usize) -> bool {
        let alvo = self.target(i);
        match self.source[i] {
            Source::Catalogue => false,
            Source::Steam => !alvo.is_empty() && !alvo.starts_with(crate::steam_loja::PREFIXO),
            Source::Xbox if alvo.starts_with(crate::xbox_loja::PREFIXO) => self.baixando.get(i) == Some(&INSTALADO),
            Source::Xbox => !alvo.is_empty(),
            Source::Local => {
                let nome = alvo.to_ascii_lowercase();
                let nome = nome.rsplit(['/', '\\']).next().unwrap_or("");
                let instalador = nome.ends_with(".msi") || ((nome.contains("setup") || nome.contains("install")) && !nome.contains("unins"));
                !alvo.is_empty() && !instalador
            }
            Source::Classics => !alvo.is_empty(),
            Source::Recomp => !alvo.is_empty(),
        }
    }

    /// O jogo instalado sem número da Steam (local, Xbox) ganha o do jogo de mesmo nome no
    /// catálogo. Devolve quantos jogos da pessoa têm número.
    ///
    /// O catálogo tem mais de cem mil títulos e isto roda no laço: cada um custa uma passada
    /// pelas letras, sem alocar, e só quando falta número em algum jogo da pessoa.
    pub fn casar_com_o_catalogo(&mut self) -> usize {
        let mut faltam: std::collections::HashMap<u64, Vec<usize>> = Default::default();
        let mut com_numero = 0;
        for i in 0..self.len() {
            if self.source[i] == Source::Catalogue { continue; }
            if self.appid[i] > 0 { com_numero += 1; }
            else if matches!(self.source[i], Source::Local | Source::Xbox) {
                if let Some(nome) = so_as_letras(self.title(i)) { faltam.entry(nome).or_default().push(i); }
            }
        }
        if !faltam.is_empty() {
            for i in 0..self.len() {
                if self.source[i] != Source::Catalogue || self.appid[i] == 0 { continue; }
                let Some(donos) = so_as_letras(self.title(i)).and_then(|nome| faltam.remove(&nome)) else { continue };
                for dono in donos {
                    self.appid[dono] = self.appid[i];
                    com_numero += 1;
                }
                if faltam.is_empty() { break; }
            }
        }
        com_numero
    }

    /// Recalcula o peso e o selo dos jogos do catálogo para a ordem escolhida.
    pub fn ordenar_catalogo(&mut self, ordem: crate::listas::Ordem, dados: &crate::listas::Dados) {
        let hoje = crate::listas::hoje();
        for i in 0..self.len() {
            if self.source[i] == Source::Catalogue {
                self.peso[i] = dados.valor(ordem, self.appid[i], hoje);
                self.selo[i] = dados.selo(ordem, self.appid[i]);
            }
        }
    }

    pub fn names_bytes(&self) -> usize {
        self.names.len()
    }

    pub fn span(&self, index: usize) -> Range<usize> {
        let (start, end) = self.title_span[index];
        start as usize..end as usize
    }
}

/// As abas do cabeçalho: ALL, FAVORITES, RECENT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    All,
    Favorites,
    Recent,
    /// Só o que está no disco e abre: de qualquer loja.
    Installed,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::All, Mode::Installed, Mode::Favorites, Mode::Recent];

    pub fn label(self) -> &'static str {
        match self {
            Mode::All => "Todos",
            Mode::Favorites => "Favoritos",
            Mode::Recent => "Recentes",
            Mode::Installed => "Instalados",
        }
    }
}

/// Uma biblioteca de exemplo, para a interface ter o que desenhar antes de a
/// conta do Xbox estar conectada.
///
/// Ela não é enfeite: sem uma biblioteca densa não dá para medir o custo real
/// de montar a tela, e medir sem carga é medir nada. Os números de tempo e de
/// conquistas variam de propósito, para que cada cartão exercite um caminho
/// diferente do desenho (com pílula, sem pílula, favorito, barra cheia, vazia).
pub fn placeholder(count: usize) -> Library {
    const TITLES: [&str; 24] = [
        "Absolum",
        "Achilles: Legends Untold",
        "Achilles: Survivor",
        "ARMORED CORE VI FIRES OF RUBICON",
        "BattleBit Remastered",
        "BioShock Infinite",
        "Black Mesa",
        "Cave Story+",
        "Conquest Dark",
        "Cuphead",
        "Cyberpunk 2077",
        "DARK SOULS III",
        "Disco Elysium",
        "ELDEN RING",
        "Escape from Duckov",
        "FINAL FANTASY VII REBIRTH",
        "Geometry Dash",
        "Hades",
        "Halo Infinite",
        "Hi-Fi RUSH",
        "Forza Horizon 5",
        "Sea of Thieves",
        "Gears 5",
        "Ori and the Will of the Wisps",
    ];

    let mut library = Library::default();
    for i in 0..count {
        let base = TITLES[i % TITLES.len()];
        let title = if i < TITLES.len() {
            base.to_string()
        } else {
            format!("{base} {}", i / TITLES.len() + 1)
        };

        let source = if i % 3 == 0 { Source::Xbox } else { Source::Steam };
        let index = library.push(&title, source, (i as u32 * 37 % 9000) + 30, 0);

        library.favorite[index] = i % 11 == 0;
        library.completion[index] = match i % 7 {
            0 => Completion::Playing,
            1 => Completion::Completed,
            2 => Completion::Backlog,
            _ => Completion::None,
        };
        let total = ((i * 13) % 50 + 12) as u16;
        library.total[index] = total;
        library.unlocked[index] = (total as usize * (i % 10) / 9) as u16;
    }
    library
}

impl Library {
    /// Guarda o endereço da arte deste jogo.
    ///
    /// É a chave do cache de capas: quando quem publica troca a arte, o
    /// endereço muda e a cópia local se invalida sozinha.
    pub fn set_cover_key(&mut self, index: usize, key: &str) {
        let start = self.cover_keys.len() as u32;
        self.cover_keys.push_str(key);
        let end = self.cover_keys.len() as u32;
        self.cover_span[index] = (start, end);
    }

    pub fn cover_key(&self, index: usize) -> &str {
        let (start, end) = self.cover_span[index];
        &self.cover_keys[start as usize..end as usize]
    }
}

impl Library {
    /// Guarda o alvo da ação principal deste título.
    ///
    /// UM CAMPO SÓ PARA OS DOIS CASOS, e não dois campos, porque é um conceito
    /// só: "o que o botão grande abre". Num título de catálogo é o endereço
    /// magnético; num jogo instalado é o que o abre — `steam://` para Steam, o
    /// caminho da pasta de aplicativos para Xbox. Quem age não precisa saber de
    /// qual origem veio; precisa saber o que abrir.
    ///
    /// Mesma técnica dos nomes e das capas: um texto corrido com um intervalo
    /// por entrada. Guardar aqui, e não numa lista paralela, é o que faz o alvo
    /// sobreviver à reordenação — e a ordem muda toda vez que a pessoa troca de
    /// aba.
    pub fn set_target(&mut self, index: usize, uri: &str) {
        let start = self.target_keys.len() as u32;
        self.target_keys.push_str(uri);
        let end = self.target_keys.len() as u32;
        self.target_span[index] = (start, end);
    }

    pub fn target(&self, index: usize) -> &str {
        let (start, end) = self.target_span[index];
        &self.target_keys[start as usize..end as usize]
    }
}

#[cfg(test)]
mod ordem_por_nome {
    use super::*;

    /// A ordem de antes, com a comparação que copiava os dois nomes a cada vez.
    fn como_era(lib: &Library) -> Vec<u32> {
        let mut order: Vec<u32> = (0..lib.len() as u32).collect();
        order.sort_by(|&a, &b| lib.title(a as usize).to_ascii_lowercase().cmp(&lib.title(b as usize).to_ascii_lowercase()));
        order
    }

    #[test]
    fn a_ordem_e_a_mesma_de_antes_e_o_catalogo_grande_nao_para_a_grade() {
        let mut lib = Library::default();
        for nome in ["Hades", "hades", "HADES", "Ábaco", "abaco", "Zelda", "", "10 Second Ninja", "2048", "Éden", "Hades II", "hades ii"] {
            lib.push(nome, Source::Catalogue, 0, 0);
        }
        assert_eq!(lib.sorted_by_title(), como_era(&lib), "empates na ordem de entrada, como antes");

        // O tamanho do catálogo de verdade.
        let mut grande = Library::default();
        let mut semente = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..100_000 {
            let mut nome = String::new();
            for _ in 0..(8 + (semente % 24) as usize) {
                semente ^= semente << 13;
                semente ^= semente >> 7;
                semente ^= semente << 17;
                nome.push((b"abcdefgh ABCDEFGH:0123"[(semente % 22) as usize]) as char);
            }
            grande.push(&nome, Source::Catalogue, 0, 0);
        }
        let inicio = std::time::Instant::now();
        let nova = grande.sorted_by_title();
        let agora = inicio.elapsed();
        let inicio = std::time::Instant::now();
        let velha = como_era(&grande);
        let antes = inicio.elapsed();
        assert_eq!(nova, velha);
        eprintln!("ordem por nome de 100 mil: {agora:?} agora, {antes:?} antes");
        assert!(agora < antes, "{agora:?} contra {antes:?}");
    }
}

#[cfg(test)]
mod consoles {
    use super::*;

    /// O jogo que a pessoa tem e o cartão dele nas fontes eram dois itens iguais nos Clássicos.
    #[test]
    fn o_classico_dela_e_o_das_fontes_sao_um_item_so() {
        let mut lib = Library::default();
        let por = |lib: &mut Library, nome: &str, fonte: Source, console: &'static str| {
            let i = lib.push(nome, fonte, 0, 0);
            if fonte == Source::Classics { lib.set_target(i, "x"); }
            lib.plataforma[i] = console;
            i
        };
        use Source::{Catalogue as C, Classics as M};
        let bananza = por(&mut lib, "Donkey Kong Bananza (USA) [v1.0]", M, "Nintendo Switch 2");
        let usa = por(&mut lib, "Resident Evil 4 (USA)", M, "PlayStation 2");
        let japao = por(&mut lib, "Biohazard 4 (Japan)", M, "PlayStation 2");
        let bio = por(&mut lib, "BioShock Infinite", M, "PlayStation 3");
        let deles = [por(&mut lib, "Donkey Kong Bananza", C, "Nintendo Switch 2"), por(&mut lib, "Resident Evil 4", C, "PlayStation 2")];
        lib.por_outros_nomes(deles[1], "Biohazard 4\nBiohazard 4: Special Edition");
        let gc = por(&mut lib, "Resident Evil 4", C, "GameCube");
        let completa = por(&mut lib, "BioShock Infinite - The Complete Edition", C, "PlayStation 3");
        let comum = por(&mut lib, "BioShock Infinite", C, "PlayStation 3");
        let outro = por(&mut lib, "Resident Evil 5", C, "PlayStation 2");
        let ve = |lib: &Library, busca: &str| { let mut v = lib.filtered(&lib.sorted_by_title(), busca, Mode::All, Some(M), None); v.sort_unstable(); v.into_iter().map(|i| i as usize).collect::<Vec<_>>() };
        assert_eq!(ve(&lib, ""), vec![bananza, usa, japao, bio, gc, completa, outro], "o de outro console, a outra edição e o outro jogo ficam");
        assert_eq!([bananza, usa, japao, bio, gc].map(|i| lib.no_catalogo(i).map(|c| c as usize)), [Some(deles[0]), Some(deles[1]), Some(deles[1]), Some(comum), None], "o cartão escondido continua ao alcance");
        // O nome de dentro do arquivo é outro: vale o do cartão de onde ele foi baixado.
        let mut lib = Library::default();
        let dbz = por(&mut lib, "DBZ Budokai HD", M, "Xbox 360");
        lib.por_outros_nomes(dbz, "Dragon Ball Z: Budokai HD Collection");
        let (cartao, ps3) = (por(&mut lib, "Dragon Ball Z: Budokai HD Collection", C, "Xbox 360"), por(&mut lib, "Dragon Ball Z: Budokai HD Collection", C, "PlayStation 3"));
        assert_eq!((ve(&lib, ""), lib.no_catalogo(dbz)), (vec![dbz, ps3], Some(cartao as u32)));
        assert_eq!(ve(&lib, "dragon ball"), vec![dbz, ps3], "a busca acha o dela pelo nome do cartão");
        // Sem a edição comum, uma só parecida é ela; duas parecidas, não se sabe, e nenhuma some.
        let mut lib = Library::default();
        let meu = por(&mut lib, "Stranglehold", M, "PlayStation 3");
        let uma = por(&mut lib, "Stranglehold: Collectors Edition", C, "PlayStation 3");
        assert_eq!((ve(&lib, ""), lib.no_catalogo(meu)), (vec![meu], Some(uma as u32)));
        let duas = por(&mut lib, "Stranglehold - Gold Edition", C, "PlayStation 3");
        assert_eq!((ve(&lib, ""), lib.no_catalogo(meu)), (vec![meu, uma, duas], None));
    }

    /// Quanto custam a conta dos repetidos (uma vez por troca da biblioteca) e o filtro dos Clássicos.
    #[test]
    #[ignore = "medida"]
    fn medida_dos_repetidos() {
        let mut lib = Library::default();
        for n in 0..40_000usize {
            let i = lib.push(&format!("{} Jogo de Console {n}", ["The", "Final", "Super", "Dragon", "Virtua"][n % 5]), Source::Catalogue, 0, 0);
            lib.plataforma[i] = ["PlayStation 2", "Nintendo Switch 2", "Xbox 360", "Super Nintendo"][n % 4];
            if n % 10 == 0 { lib.por_outros_nomes(i, "Outro nome\nMais um"); }
        }
        for (nome, console) in [("Final Jogo de Console 6 (USA)", "Xbox 360"), ("Donkey Kong Bananza", "Nintendo Switch 2")] {
            let i = lib.push(nome, Source::Classics, 0, 0);
            lib.set_target(i, "x");
            lib.plataforma[i] = console;
        }
        let ordem = lib.sorted_by_title();
        let t = std::time::Instant::now();
        println!("repetidos {:?} em {:?}", lib.ja_nos_classicos(), t.elapsed());
        for busca in ["", "console 39"] {
            let t = std::time::Instant::now();
            for _ in 0..50 { std::hint::black_box(lib.filtered(&ordem, busca, Mode::All, Some(Source::Classics), None)); }
            println!("filtro {busca:?} {:?}", t.elapsed() / 50);
        }
    }

    /// O cartão juntado responde por todos os nomes, também depois de a biblioteca ser emendada ou copiada.
    #[test]
    fn a_busca_acha_por_qualquer_nome_do_jogo() {
        let mut peca = Library::default();
        peca.push("Okami", Source::Catalogue, 0, 0);
        let i = peca.push("Resident Evil 4", Source::Catalogue, 0, 0);
        peca.plataforma[i] = "PlayStation 2";
        peca.por_outros_nomes(i, "Biohazard 4");
        let mut lib = Library::default();
        lib.push("Hades", Source::Steam, 0, 1);
        lib.emendar(&peca);
        let mut copia = Library::default();
        lib.copy_entry(2, &mut copia);
        for (lib, i) in [(&peca, 1), (&lib, 2), (&copia, 0)] {
            assert_eq!(lib.filtered(&lib.sorted_by_title(), "biohazard", Mode::All, Some(Source::Classics), None), vec![i as u32]);
            assert!(lib.se_chama(i, "BIOHAZARD 4") && lib.se_chama(i, "resident evil 4") && !lib.se_chama(i, "Biohazard"));
            assert_eq!(lib.origem(i), "PlayStation 2");
        }
        assert_eq!(lib.origem(0), Source::Steam.label());
        lib.clear();
        assert_eq!(lib.push("Hades", Source::Steam, 0, 1), 0);
        assert_eq!(lib.outros_nomes(0), "");
    }

    /// O jogo de console das fontes sai do Catálogo e entra nos Clássicos, e o filtro
    /// de console junta o baixado e o instalado pelo mesmo nome.
    #[test]
    fn console_vai_para_os_classicos_e_o_filtro_separa() {
        let mut lib = Library::default();
        let pc = lib.push("Hades", Source::Catalogue, 0, 0);
        let ps2 = lib.push("Okami", Source::Catalogue, 0, 0);
        lib.plataforma[ps2] = console_do_codigo("ps2");
        let ns = lib.push("Zelda", Source::Catalogue, 0, 0);
        lib.plataforma[ns] = console_do_codigo("ns");
        let rom = lib.push("Shadow of the Colossus", Source::Classics, 0, 0);
        lib.set_target(rom, "x");
        lib.plataforma[rom] = "PlayStation 2";
        let ordem = lib.sorted_by_title();
        let ids = |v: Vec<u32>| { let mut v: Vec<usize> = v.into_iter().map(|i| i as usize).collect(); v.sort(); v };
        assert_eq!(ids(lib.filtered(&ordem, "", Mode::All, Some(Source::Catalogue), None)), vec![pc]);
        assert_eq!(ids(lib.filtered(&ordem, "", Mode::All, Some(Source::Classics), None)), vec![ps2, ns, rom]);
        assert_eq!(ids(lib.filtered(&ordem, "", Mode::All, Some(Source::Classics), Some("PlayStation 2"))), vec![ps2, rom]);
        // A ordem escolhida vale só para o Catálogo; empate e quem não tem o dado, de A a Z.
        let abc = [lib.push("Abzu", Source::Catalogue, 0, 0), lib.push("Braid", Source::Catalogue, 0, 0)];
        lib.peso[pc] = 7;
        let ordem = lib.sorted_by_title();
        let grade = |lib: &Library| lib.filtered(&ordem, "", Mode::All, Some(Source::Catalogue), None).into_iter().map(|i| i as usize).collect::<Vec<_>>();
        assert_eq!(grade(&lib), vec![pc, abc[0], abc[1]]);
        lib.peso[pc] = 0;
        assert_eq!(grade(&lib), vec![abc[0], abc[1], pc]);
        // O jogo local ganha o número do mesmo nome no catálogo; o que não está lá, não.
        let meu = lib.push("BRAID™", Source::Local, 0, 0);
        let so_meu = lib.push("Jogo que só eu tenho", Source::Local, 0, 0);
        lib.appid[abc[1]] = 26800;
        assert_eq!(lib.casar_com_o_catalogo(), 1);
        assert_eq!((lib.appid[meu], lib.appid[so_meu]), (26800, 0));
        assert_eq!(console_do_codigo("PC"), "");
        assert_eq!(console_do_codigo("psx_psp"), "PlayStation", "o jogo é de PS1, e é o emulador de PS1 que abre");
        assert_eq!((console_do_codigo("ColecoVision"), console_do_codigo("Atari Lynx"), console_do_codigo("FDS")), ("ColecoVision", "Atari Lynx", "Famicom Disk System"));
        assert_eq!((console_do_codigo("NEC PC Engine CD"), console_do_codigo("Mattel Intellivision")), ("PC Engine CD", "Intellivision"));
        assert_eq!(console_do_codigo("Sega Mega Drive/Genesis"), "Mega Drive");
        assert_eq!((console_do_codigo("SEGA PICO"), console_do_codigo("Amstrad GX4000"), console_do_codigo("Console novo")), ("Sega Pico", "Amstrad GX4000", "Outros consoles"));
        assert_eq!((console_do_codigo("gb"), console_do_codigo("GBC")), ("Game Boy", "Game Boy Color"));
        // Todo console dos emuladores e das fontes tem de ter o nome dele no LaunchBox: é dele
        // que saem a capa e a ficha.
        for s in crate::emulators::System::ALL {
            assert!(crate::launchbox_fichas::plataforma_do_codigo(s.label()).is_some(), "{}", s.label());
        }
        for c in ["ns", "ns2", "ps1", "ps2", "ps3", "ps4", "ps5", "psp", "psx_psp", "psv", "x360", "xbox", "xone", "wii", "wiiu", "gc", "nds", "3ds",
            "dc", "n64", "snes", "nes", "gba", "gb/gbc", "gb", "gbc", "3do", "mame", "sega mega drive/genesis", "sega saturn", "sega cd/mega cd",
            "sega game gear", "sega master system", "sega sg-1000", "atari 2600", "atari jaguar", "turbografx", "nec pc engine cd-turbografx-cd",
            "nec pc engine cd", "fds", "nintendo virtual boy", "mattel intellivision", "bandai wonderswan/wonderswan color", "snk neo geo pocket/neo geo pocket color", "colecovision", "atari lynx", "atari 7800"] {
            assert_ne!(console_do_codigo(c), "Outros consoles", "{c}");
            assert!(crate::launchbox_fichas::plataforma_do_codigo(c).is_some(), "{c}");
        }
    }
}
