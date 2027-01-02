//! A FICHA DE UM JOGO, num arquivo só dela: `fichas_prontas` faz a conta deste texto para saber se o que outra
//! versão do Matrix guardou ainda vale. Aqui mora só a definição; o que se faz com ela está em `sources`.
use serde::Deserialize;

/// O que a ficha mostra de um jogo, vindo da loja Steam: o mesmo tipo de
/// informação que o Hydra exibe (nota, lançamento, estúdio, gêneros).
#[derive(Clone, Debug, Default, serde::Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GameInfo {
    /// Veio do lote (sem conquistas nem Metacritic): a busca de um em um completa.
    pub parcial: bool,
    pub appid: u32,
    pub name: String,
    pub description: String,
    pub developers: String,
    pub publishers: String,
    /// Como a loja escreve ("24/fev./2017"); vazio se não houver.
    pub release: String,
    /// "2017", tirado da data.
    pub year: String,
    pub genres: String,
    /// 0 quando não há nota do Metacritic.
    pub metacritic: u8,
    /// "Extremamente positivas"; vazio sem avaliações.
    pub reviews: String,
    /// Porcentagem de avaliações positivas e o total.
    pub reviews_pct: u8,
    pub reviews_total: u32,
    /// 0 sem suporte, 1 parcial, 2 total.
    pub controller: u8,
    /// Quantas conquistas a loja lista; 0 sem conquistas.
    pub achievements_total: u32,
    /// As conquistas em destaque na página da loja: (nome, endereço do ícone).
    pub achievements: Vec<(String, String)>,
    /// A arte horizontal (hero) já está no cache `heroes`, pronta para subir.
    #[serde(skip)]
    pub hero: bool,
    /// As capturas de tela da loja (1920×1080), na ordem da página.
    pub screenshots: Vec<String>,
    /// O manifesto DASH (H.264) do trailer em destaque; vazio sem trailer.
    pub trailer: String,
    /// O HowLongToBeat e as notas do Metacritic já foram buscados (ver `buscar_extras`).
    /// A busca ao fundo não os pede: só a ficha aberta.
    pub extras: bool,
    /// Quanto tempo leva para terminar, do HowLongToBeat: (rótulo, duração), até três.
    /// "História", "12½ h".
    pub hltb: Vec<(String, String)>,
    /// Os tempos de `hltb` já foram pedidos até o minuto. As fichas de antes os têm de meia em meia hora.
    pub horas_exatas: bool,
    /// O nome do jogo no endereço do Metacritic, tirado do link que a loja dá.
    pub meta_slug: String,
    /// Quantas críticas formam a nota do Metacritic.
    pub meta_criticas: u32,
    /// A nota dos usuários do Metacritic vezes dez (85 = 8,5); 0 sem nota.
    pub meta_usuarios: u8,
    /// Quantas avaliações de usuários.
    pub meta_avaliacoes: u32,
    /// "Aclamação universal", "Geralmente favoráveis"…
    pub meta_frase: String,
    /// O selo "Must-play" do Metacritic.
    pub meta_must: bool,
    /// A arte de fundo quando ela não é a da Steam (ficha do LaunchBox).
    pub fundo: String,
    /// A plataforma, no nome do LaunchBox ("Sony Playstation 2"); vazia nas da Steam.
    pub plataforma: String,
    /// A lista inteira de conquistas que veio de fora da Steam (Exophase): nome, descrição,
    /// ícone e quantos por cento dos jogadores têm.
    pub lista_conquistas: Vec<(String, String, String, f32)>,
    /// O Exophase respondeu. Sem isto, lista vazia é "não deu para saber", e a ficha aberta
    /// depois de uma hora pergunta de novo.
    #[serde(default)]
    pub conquistas_vistas: bool,
    /// De onde vem a nota dos jogadores (`reviews*`): vazio é a Steam; "LaunchBox" nas
    /// fichas dos consoles, com a nota da comunidade de lá.
    #[serde(default)]
    pub fonte_avaliacoes: String,
    /// Até quantos jogam juntos ("1-2"), da ficha do LaunchBox.
    #[serde(default)]
    pub jogadores: String,
    /// A revisão da ficha do LaunchBox guardada (ver `REV_LB`).
    #[serde(default)]
    pub rev_lb: u8,
}
