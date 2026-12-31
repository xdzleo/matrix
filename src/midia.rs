//! A mídia da ficha: o trailer de gameplay e as capturas de tela da loja.
//!
//! O QUE A LOJA DÁ: a Steam não serve mais MP4 inteiro; o trailer vem em DASH, um
//! arquivo de início (`init-stream`) e pedaços de três segundos (`chunk-stream`), todos
//! MP4 fragmentado. Juntar o início com os pedaços, na ordem, dá um MP4 que o próprio
//! Windows toca. As capturas são JPG de 1920×1080.
//!
//! QUEM DECODIFICA: o Windows. O vídeo passa pelo Media Foundation (H.264 por hardware
//! quando a placa tem, sem codec embarcado), e as imagens pelo WIC, o mesmo das capas.
//! Tudo numa thread só dela: o laço de desenho só copia o último quadro pronto para a
//! textura da placa, uma cópia de 3,6 MB quando há quadro novo e nada quando não há.
//!
//! O VÍDEO É MUDO, como a vitrine de uma loja de console: ele toca sozinho atrás da
//! ficha, em laço, e para quando a ficha fecha ou a pessoa troca de imagem.
//!
//! O DISCO GUARDA O QUE JÁ VEIO (`%LOCALAPPDATA%\Vitrine\midia`): a segunda visita a uma
//! ficha toca na hora, sem rede.
//!
//! A MESMA TEXTURA ABRE A FOTO E O VÍDEO DO WHATSAPP (`Item::Foto`, `Item::Video`), da
//! tela cheia da conversa. Esse vídeo tem SOM (um segundo leitor do mesmo arquivo
//! entrega PCM ao alto-falante pelo `cpal`), toca uma vez e pausa. Nada é esticado: o
//! quadro entra inteiro na textura de 16:9, com barras pretas, e o vídeo gravado em pé
//! no celular (girado nos metadados) é desvirado.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;

/// O tamanho da textura da mídia: 720p, o mesmo do trailer escolhido.
pub const W: u32 = 1280;
pub const H: u32 = 720;
#[cfg(test)]
const PITCH: usize = W as usize * 4;
/// O vídeo de fundo (PS5ish e Xbox) ocupa a tela inteira: sobe em 1080p, o melhor que a loja
/// tem. Vídeo menor que isso continua em W×H, sem ser inchado à toa.
const ALTA: (usize, usize) = (1920, 1080);
/// Acima desta duração o trailer em 1080p passaria do teto do download: fica o de 720p.
const ALTA_ATE_S: f64 = 200.0;
/// O maior tamanho de uma captura na placa: o da loja. A ficha a mostra na tela inteira.
const CAPTURA_W: u32 = 1920;
const CAPTURA_H: u32 = 1080;
/// Teto do download de um trailer: nenhum trailer de loja de 720p chega perto.
const MAX_TRAILER: usize = 160 * 1024 * 1024;
const MAX_CHUNKS: u32 = 160;

/// O que a ficha mostra: o trailer (o manifesto DASH) ou uma captura (o JPG).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Trailer(String),
    /// Quatro trechos curtos do trailer, em alta, mudos e em laço (ver `baixar_trecho`).
    Micro(String),
    /// O trailer com a faixa de som dele (ver `Player::set_volume`), em laço.
    TrailerSom(String),
    Shot(String),
    /// Uma foto do disco.
    Foto(PathBuf),
    /// Um vídeo do disco, com som, uma vez.
    Video(PathBuf),
    /// Um vídeo do disco, mudo, em laço.
    Laco(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Loading,
    Showing,
    Failed,
    /// O vídeo chegou ao fim (o último quadro fica na tela).
    Ended,
}

struct Frame {
    generation: u64,
    quadro: Quadro,
}

/// Uma imagem pronta para a placa, em BGRA. O vídeo e as fotos vêm em W×H; a captura da
/// loja, no tamanho e na proporção dela.
pub struct Quadro {
    pub bgra: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

impl Quadro {
    fn de_video(bgra: Vec<u8>) -> Self {
        Self { bgra, w: W, h: H }
    }
    fn da_tela(bgra: Vec<u8>, tela: (usize, usize)) -> Self {
        Self { bgra, w: tela.0 as u32, h: tela.1 as u32 }
    }
}

/* A TROCA DE IMAGEM NA GALERIA. Trocar apagava a imagem da tela, mostrava o fundo do jogo
 * enquanto a nova era lida e acendia a nova do zero: cada LB ou RB dava uma piscada. Agora a
 * de antes fica até a nova estar pronta, a nova sobe na OUTRA vaga da placa e uma passa para
 * a outra. Só vale dentro da mesma ficha: a imagem de um jogo nunca fica atrás de outro. */
#[derive(Default)]
pub struct Palco {
    /// A vaga (0 ou 1) que está na tela.
    pub vaga: usize,
    dona: u32,
    trocando: Option<Instant>,
}

/// Passando disto, a troca avisa que está carregando.
const DEMORA: Duration = Duration::from_millis(700);

impl Palco {
    /// O item pedido mudou. `dona`: o jogo da ficha (0 fora dela); `mostrando`: há imagem na
    /// tela. Devolve se ela continua lá à espera da nova.
    pub fn mudou(&mut self, dona: u32, mostrando: bool, agora: Instant) -> bool {
        let fica = dona != 0 && dona == self.dona && mostrando;
        self.dona = dona;
        self.trocando = fica.then_some(agora);
        fica
    }
    /// O item novo não veio: devolve se a imagem de antes, que esperava por ele, deve sair.
    pub fn falhou(&mut self) -> bool {
        self.trocando.take().is_some()
    }
    /// A imagem nova só entra depois que a passagem anterior terminou: a vaga que ela ocupa
    /// ainda está sumindo na tela.
    pub fn pode_receber(&self, passando: bool) -> bool {
        self.trocando.is_none() || !passando
    }
    /// Um quadro vai para a placa. `true`: é o primeiro da troca, e foi para a outra vaga.
    pub fn chegou(&mut self) -> bool {
        let nova = self.trocando.take().is_some();
        if nova {
            self.vaga = 1 - self.vaga;
        }
        nova
    }
    pub fn demora(&self, agora: Instant) -> bool {
        self.trocando.is_some_and(|t| agora >= t + DEMORA)
    }
    /// Quando a espera vira demora, para o laço acordar.
    pub fn prazo(&self) -> Option<Instant> {
        self.trocando.map(|t| t + DEMORA)
    }
}

/* O QUADRO DO VÍDEO VOLTA. Cada quadro pedia 3,7 MB novos ao Windows e os devolvia em seguida:
 * o Windows zera e mapeia as 900 páginas a cada vez, 60 vezes por segundo. Agora o que a tela já
 * mandou à placa volta para a thread do vídeo. Um só, e só enquanto o vídeo dele toca. */
#[derive(Default)]
struct Reuso {
    /// O pedido que está tocando (0: nenhum, e nada fica guardado).
    dono: u64,
    /// Quantos bytes tem um quadro dele.
    tamanho: usize,
    livre: Option<Vec<u8>>,
}

struct Shared {
    frame: Mutex<Option<Frame>>,
    reuso: Mutex<Reuso>,
    status: AtomicU8,
    generation: AtomicU64,
    /// O vídeo do WhatsApp parado pela pessoa.
    paused: Arc<std::sync::atomic::AtomicBool>,
    /// Os bits do volume, de 0 a 1.
    volume: Arc<AtomicU32>,
}

impl Shared {
    fn current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Acquire) == generation
    }
    fn set_status(&self, generation: u64, status: Status) {
        if self.current(generation) {
            self.status.store(status as u8, Ordering::Release);
            crate::wake::notify();
        }
    }
    /// Publica um quadro, se ele ainda é do item pedido. O anterior, não lido, sai.
    fn publish(&self, generation: u64, quadro: Quadro) {
        if !self.current(generation) {
            return;
        }
        let nao_lido = self.frame.lock().ok().and_then(|mut slot| slot.replace(Frame { generation, quadro }));
        if let Some(antes) = nao_lido {
            self.devolver(antes.generation, antes.quadro);
        }
        self.status.store(Status::Showing as u8, Ordering::Release);
        crate::wake::notify();
    }
    /// O quadro já foi usado. Só volta para o vídeo de onde veio: as barras pretas dele são as
    /// mesmas, e a cópia escreve por cima do resto.
    fn devolver(&self, generation: u64, quadro: Quadro) {
        let bgra = quadro.bgra;
        if let Ok(mut r) = self.reuso.lock() {
            if r.dono == generation && r.livre.is_none() && bgra.len() == r.tamanho {
                r.livre = Some(bgra);
            }
        }
    }
    /// O buffer do próximo quadro: o devolvido, ou um novo, todo preto.
    fn folha(&self, tamanho: usize) -> Vec<u8> {
        self.reuso.lock().ok().and_then(|mut r| r.livre.take()).filter(|b| b.len() == tamanho).unwrap_or_else(|| vec![0u8; tamanho])
    }
}

/// Enquanto vive, os quadros deste vídeo voltam; ao sair, o guardado é solto.
struct Tocando<'a>(&'a Shared);

impl<'a> Tocando<'a> {
    fn novo(shared: &'a Shared, generation: u64, tamanho: usize) -> Self {
        if let Ok(mut r) = shared.reuso.lock() {
            *r = Reuso { dono: generation, tamanho, livre: None };
        }
        Self(shared)
    }
}

impl Drop for Tocando<'_> {
    fn drop(&mut self) {
        if let Ok(mut r) = self.0.reuso.lock() {
            *r = Reuso::default();
        }
    }
}

enum Cmd {
    Show(Item, u64),
    Stop,
}

/// O lado da tela: diz o que mostrar e recolhe o quadro pronto.
pub struct Player {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Shared>,
    current: Option<Item>,
    /// As capturas vizinhas, trazidas ao disco por outra thread (ver `adiantar`).
    vizinhas: Vec<String>,
    adianta: Option<mpsc::Sender<Vec<String>>>,
}

impl Player {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared { frame: Mutex::new(None), reuso: Default::default(), status: AtomicU8::new(0), generation: AtomicU64::new(0), paused: Default::default(), volume: Arc::new(AtomicU32::new(1.0f32.to_bits())) });
        let worker = shared.clone();
        let _ = std::thread::Builder::new().name("midia".into()).spawn(move || run(rx, worker));
        Self { tx, shared, current: None, vizinhas: Vec::new(), adianta: None }
    }

    /// As capturas ao lado da que está na tela: baixadas antes de serem pedidas, para o LB e
    /// o RB não esperarem a rede. A thread nasce na primeira ficha; só a última lista vale.
    pub fn adiantar(&mut self, vizinhas: Vec<String>) {
        if vizinhas.is_empty() || vizinhas == self.vizinhas {
            return;
        }
        self.vizinhas = vizinhas.clone();
        let tx = self.adianta.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            let _ = std::thread::Builder::new().name("midia-adianta".into()).spawn(move || adiantar(rx));
            tx
        });
        let _ = tx.send(vizinhas);
    }

    /// Pede um item (ou nada). Devolve se mudou: a tela esquece o quadro antigo.
    pub fn show(&mut self, item: Option<Item>) -> bool {
        if self.current == item {
            return false;
        }
        self.current = item.clone();
        self.shared.paused.store(false, Ordering::Release);
        if matches!(item, Some(Item::Video(_))) {
            self.set_volume(1.0);
        }
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut slot) = self.shared.frame.lock() {
            *slot = None;
        }
        match item {
            Some(item) => {
                self.shared.status.store(Status::Loading as u8, Ordering::Release);
                let _ = self.tx.send(Cmd::Show(item, generation));
            }
            None => {
                self.shared.status.store(Status::Idle as u8, Ordering::Release);
                let _ = self.tx.send(Cmd::Stop);
            }
        }
        true
    }

    /// Há quadro novo esperando? Barato: o laço pergunta antes de dormir.
    pub fn has_frame(&self) -> bool {
        self.shared.frame.lock().map(|s| s.is_some()).unwrap_or(false)
    }

    /// O quadro novo, se houver e ainda for do item pedido.
    pub fn take(&self) -> Option<Quadro> {
        let frame = self.shared.frame.lock().ok()?.take()?;
        self.shared.current(frame.generation).then_some(frame.quadro)
    }

    /// O quadro de `take` já foi copiado para a placa: a memória dele serve ao próximo.
    pub fn devolver(&self, quadro: Quadro) {
        self.shared.devolver(self.shared.generation.load(Ordering::Acquire), quadro);
    }

    pub fn status(&self) -> Status {
        match self.shared.status.load(Ordering::Acquire) {
            1 => Status::Loading,
            2 => Status::Showing,
            3 => Status::Failed,
            4 => Status::Ended,
            _ => Status::Idle,
        }
    }

    /// Pausa ou continua o vídeo (o som junto).
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Release);
    }

    /// O volume do que está tocando, de 0 a 1.
    pub fn set_volume(&self, volume: f32) {
        self.shared.volume.store(volume.to_bits(), Ordering::Release);
    }

    pub fn paused(&self) -> bool {
        self.shared.paused.load(Ordering::Acquire)
    }

    /// Toca de novo o item atual, do começo.
    pub fn restart(&mut self) {
        if let Some(item) = self.current.take() {
            self.show(Some(item));
        }
    }
}

/* ------------------------------------------------------------------ */
/* A thread                                                           */
/* ------------------------------------------------------------------ */

fn root() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?.join("Vitrine").join("midia");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Nome de arquivo estável para um endereço, sem a parte que muda (`?t=`).
fn cache_name(url: &str, ext: &str) -> String {
    let base = url.split('?').next().unwrap_or(url);
    let mut h: u64 = 0xcbf29ce484222325;
    for b in base.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.{ext}")
}

fn run(rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let Some(client) = cliente() else { return };
    let Some(dir) = root() else { return };
    // Quem já tinha a pasta grande de antes do teto: cabe nele na primeira abertura.
    podar(&dir, CACHE_MAX);
    let mut podada = Instant::now();
    let mut next: Option<Cmd> = None;
    loop {
        let cmd = match next.take() {
            Some(c) => c,
            None => match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            },
        };
        let (item, generation) = match cmd {
            Cmd::Stop => continue,
            Cmd::Show(item, generation) => (item, generation),
        };
        // O Matrix fica dias aberto: o prazo dos vídeos também vence sem reabrir.
        if podada.elapsed() > Duration::from_secs(6 * 3600) {
            podar(&dir, CACHE_MAX);
            podada = Instant::now();
        }
        let result = match &item {
            Item::Shot(url) => show_shot(&rt, &client, &dir, url).map(|quadro| shared.publish(generation, quadro)),
            Item::Trailer(url) => play_trailer(&rt, &client, &dir, url, false, generation, &shared, &rx, &mut next),
            Item::TrailerSom(url) => play_trailer(&rt, &client, &dir, url, true, generation, &shared, &rx, &mut next),
            Item::Micro(url) => play_micro(&rt, &client, &dir, url, generation, &shared, &rx, &mut next),
            Item::Foto(path) => std::fs::read(path)
                .map_err(|e| format!("foto: {e}"))
                .and_then(|bytes| fit_image(&bytes))
                .map(|bgra| shared.publish(generation, Quadro::de_video(bgra))),
            Item::Laco(path) => loop {
                match decode_once(path, generation, &shared, &rx, &mut next, None, false) {
                    Ok(false) => {}
                    Ok(true) => break Ok(()),
                    Err(e) => break Err(e),
                }
            },
            Item::Video(path) => decode_once(path, generation, &shared, &rx, &mut next, Some(path), false).map(|interrupted| {
                if !interrupted {
                    shared.set_status(generation, Status::Ended);
                }
            }),
        };
        if let Err(error) = result {
            eprintln!("midia: {error}");
            shared.set_status(generation, Status::Failed);
        }
    }
    unsafe {
        let _ = MFShutdown();
    }
}

fn cliente() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(40))
        .user_agent("Vitrine/1.9 (+https://store.steampowered.com)")
        .build()
        .ok()
}

/// A thread de `Player::adiantar`: só baixa o que falta no disco.
fn adiantar(rx: mpsc::Receiver<Vec<String>>) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let (Some(client), Some(dir)) = (cliente(), root()) else { return };
    while let Ok(lista) = rx.recv() {
        let mut lista = rx.try_iter().last().unwrap_or(lista);
        while !lista.is_empty() {
            let url = lista.remove(0);
            if !dir.join(cache_name(&url, "jpg")).exists() {
                let _ = captura(&rt, &client, &dir, &url);
            }
            // Andou enquanto isso: as vizinhas agora são outras.
            if let Some(nova) = rx.try_iter().last() {
                lista = nova;
            }
        }
    }
}

async fn get(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let response = client.get(url).send().await.map_err(|e| format!("rede: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("{} em {url}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|e| format!("rede: {e}"))?;
    if bytes.len() > limit {
        return Err("arquivo grande demais".into());
    }
    Ok(bytes.to_vec())
}

/// O arquivo da captura, do disco ou da rede.
fn captura(rt: &tokio::runtime::Runtime, client: &reqwest::Client, dir: &Path, url: &str) -> Result<Vec<u8>, String> {
    let path = dir.join(cache_name(url, "jpg"));
    if let Ok(b) = std::fs::read(&path) {
        tocar(&path);
        return Ok(b);
    }
    let b = rt.block_on(get(client, url, 12 * 1024 * 1024))?;
    // Pelo `.part`: um JPG cortado no meio (o PC desligou) ficava no cache e falhava
    // em toda visita, sem nunca ser baixado de novo.
    let _ = gravar(&path, &b);
    Ok(b)
}

fn show_shot(rt: &tokio::runtime::Runtime, client: &reqwest::Client, dir: &Path, url: &str) -> Result<Quadro, String> {
    abrir_captura(&captura(rt, client, dir, url)?)
}

/// A captura no tamanho dela, até `CAPTURA_W`×`CAPTURA_H`. Ela era esticada para 16:9: a dos
/// Clássicos (4:3, ou em pé) saía deformada, e a de 1080p, borrada pela redução a 720p.
fn abrir_captura(bytes: &[u8]) -> Result<Quadro, String> {
    let (iw, ih) = crate::covers::image_size(bytes).map_err(|e| format!("imagem: {e}"))?;
    if iw == 0 || ih == 0 {
        return Err("imagem vazia".into());
    }
    let k = (CAPTURA_W as f32 / iw as f32).min(CAPTURA_H as f32 / ih as f32).min(1.0);
    let lado = |v: u32| ((v as f32 * k).round() as u32).max(1);
    let (w, h) = (lado(iw), lado(ih));
    let mut bgra = crate::covers::decode_to_rgba(bytes, w, h).map_err(|e| format!("imagem: {e}"))?;
    // RGBA do WIC para o BGRA da textura (o mesmo formato do vídeo).
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok(Quadro { bgra, w, h })
}

/// O maior retângulo com a proporção da imagem dentro da tela, centrado (lados pares).
fn fit(w: usize, h: usize, tela: (usize, usize)) -> (usize, usize, usize, usize) {
    if w == 0 || h == 0 {
        return (0, 0, tela.0, tela.1);
    }
    let (mut tw, mut th) = tela;
    if w * th > h * tw {
        th = (tw * h / w).max(2) & !1;
    } else {
        tw = (th * w / h).max(2) & !1;
    }
    ((tela.0 - tw) / 2, (tela.1 - th) / 2, tw, th)
}

/// O menor tamanho com a proporção da imagem que enche a tela (lados pares). O canto é zero:
/// quem corta a sobra é `copy_frame`.
fn cobre(w: usize, h: usize, tela: (usize, usize)) -> (usize, usize, usize, usize) {
    let (bw, bh) = tela;
    if w == 0 || h == 0 {
        return (0, 0, bw, bh);
    }
    let par = |v: usize| (v + 1) & !1;
    if w * bh > h * bw { (0, 0, par((bh * w).div_ceil(h)), bh) } else { (0, 0, bw, par((bw * h).div_ceil(w))) }
}

/// Uma foto qualquer inteira na textura, com barras pretas, sem esticar.
fn fit_image(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let (w, h) = crate::covers::image_size(bytes).map_err(|e| format!("imagem: {e}"))?;
    let (x0, y0, tw, th) = fit(w as usize, h as usize, (W as usize, H as usize));
    let rgba = crate::covers::decode_to_rgba(bytes, tw as u32, th as u32).map_err(|e| format!("imagem: {e}"))?;
    let pitch = W as usize * 4;
    let mut out = vec![0u8; pitch * H as usize];
    for y in 0..th {
        let src = &rgba[y * tw * 4..(y + 1) * tw * 4];
        let dst = &mut out[(y0 + y) * pitch + x0 * 4..(y0 + y) * pitch + (x0 + tw) * 4];
        for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
    }
    Ok(out)
}

/* ---------------- trailer: DASH para MP4 ---------------- */

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    Some(&tag[start..end])
}

/// `PT1M23.5S` em segundos.
fn iso_seconds(value: &str) -> Option<f64> {
    let rest = value.strip_prefix("PT")?;
    let (mut total, mut number) = (0.0, String::new());
    for c in rest.chars() {
        match c {
            'H' => { total += number.parse::<f64>().ok()? * 3600.0; number.clear(); }
            'M' => { total += number.parse::<f64>().ok()? * 60.0; number.clear(); }
            'S' => { total += number.parse::<f64>().ok()?; number.clear(); }
            _ => number.push(c),
        }
    }
    Some(total)
}

/// Os endereços do início e dos pedaços da versão de vídeo mais perto de `alvo` linhas, ou do som
/// (`tipo` é o `contentType` do manifesto).
fn dash_plan(mpd: &str, mpd_url: &str, tipo: &str, alvo: u32) -> Result<Vec<String>, String> {
    // `attr` já procura o primeiro ` nome="` do texto; cortar um byte antes do achado
    // caía no meio de uma letra acentuada (e no zero, abaixo do começo).
    let total = attr(mpd, "mediaPresentationDuration").and_then(iso_seconds)
        .ok_or("manifesto sem duração")?;
    let video = mpd.split("<AdaptationSet").find(|s| s.contains(&format!("contentType=\"{tipo}\""))).ok_or("manifesto sem essa faixa")?;
    let mut best: Option<(&str, u32)> = None;
    for rep in video.split("<Representation").skip(1) {
        let tag = &rep[..rep.find('>').unwrap_or(rep.len())];
        let Some(height) = attr(tag, "height").and_then(|h| h.parse::<u32>().ok()).or((tipo != "video").then_some(alvo)) else { continue };
        let score = |h: u32| if h <= alvo { alvo - h } else { (h - alvo) * 4 };
        if best.is_none_or(|(_, b)| score(height) < score(b)) {
            best = Some((rep, height));
        }
    }
    let (rep, _) = best.ok_or("manifesto sem versões de vídeo")?;
    let rep_tag = &rep[..rep.find('>').unwrap_or(rep.len())];
    let id = attr(rep_tag, "id").ok_or("versão sem id")?;
    let tpl_at = rep.find("<SegmentTemplate").ok_or("versão sem modelo")?;
    let tpl = &rep[tpl_at..rep[tpl_at..].find('>').map_or(rep.len(), |e| tpl_at + e)];
    let init = attr(tpl, "initialization").ok_or("sem início")?;
    let media = attr(tpl, "media").ok_or("sem pedaços")?;
    let timescale = attr(tpl, "timescale").and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0);
    let start = attr(tpl, "startNumber").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
    let count = match attr(tpl, "duration").and_then(|v| v.parse::<f64>().ok()) {
        Some(d) => ((total / (d / timescale)).ceil() as u32).clamp(1, MAX_CHUNKS),
        /* A LINHA DO TEMPO (os trailers do Xbox): cada `<S d=".." r="..">` são 1 + r pedaços
         * de `d`. O `r="-1"` repete até o fim da duração total. */
        None => {
            let corpo = &rep[tpl_at..];
            let linha = corpo.find("<SegmentTimeline").map(|i| &corpo[i..corpo.find("</SegmentTimeline>").unwrap_or(corpo.len())]).ok_or("sem duração do pedaço")?;
            let (mut n, mut tempo) = (0u32, 0.0f64);
            for s in linha.split("<S ").skip(1) {
                let tag = &s[..s.find('>').unwrap_or(s.len())];
                let d = attr(&format!(" {tag}"), "d").and_then(|v| v.parse::<f64>().ok()).ok_or("pedaço sem duração")? / timescale;
                let r = attr(&format!(" {tag}"), "r").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                let vezes = if r < 0 { ((total - tempo) / d).ceil().max(1.0) as u32 } else { r as u32 + 1 };
                n += vezes;
                tempo += d * vezes as f64;
            }
            n.clamp(1, MAX_CHUNKS)
        }
    };
    let base = &mpd_url[..mpd_url.split('?').next().unwrap_or(mpd_url).rfind('/').ok_or("endereço do manifesto")? + 1];
    let fill = |t: &str, n: u32| {
        let t = t.replace("$RepresentationID$", id);
        match (t.find("$Number"), t.find("$Number").and_then(|i| t[i + 1..].find('$').map(|e| i + 1 + e))) {
            (Some(a), Some(b)) => {
                let spec = &t[a + 7..b];
                let width = spec.strip_prefix('%').and_then(|s| s.strip_prefix('0')).and_then(|s| s.strip_suffix('d')).and_then(|w| w.parse::<usize>().ok()).unwrap_or(0);
                format!("{base}{}{:0width$}{}", &t[..a], n, &t[b + 1..])
            }
            _ => format!("{base}{t}"),
        }
    };
    let mut urls = vec![fill(init, 0)];
    urls.extend((start..start + count).map(|n| fill(media, n)));
    Ok(urls)
}

#[allow(clippy::too_many_arguments)]
fn play_trailer(
    rt: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    dir: &Path,
    mpd_url: &str,
    com_som: bool,
    generation: u64,
    shared: &Shared,
    rx: &mpsc::Receiver<Cmd>,
    next: &mut Option<Cmd>,
) -> Result<(), String> {
    // Com som é o fundo da tela inteira, em alta; o da ficha e o da capa, pequenos, em 720p.
    let path = dir.join(cache_name(mpd_url, if com_som { "alta.mp4" } else { "mp4" }));
    let som = dir.join(cache_name(mpd_url, "som.mp4"));
    // O som que falta não segura o vídeo: sem ele, toca mudo.
    let faixas = [("video", &path), ("audio", &som)];
    for (tipo, path) in faixas.into_iter().take(1 + com_som as usize).filter(|(_, p)| !p.exists()) {
        match baixar_faixa(rt, client, mpd_url, tipo, com_som, path, || shared.current(generation)) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(e) if tipo == "audio" => eprintln!("midia: som do trailer: {e}"),
            Err(e) => return Err(e),
        }
    }
    // Toca em laço até outro pedido.
    let som = Some(som.as_path()).filter(|s| com_som && s.exists());
    tocar(&path);
    if let Some(som) = som {
        tocar(som);
    }
    loop {
        if decode_once(&path, generation, shared, rx, next, som, com_som)? {
            return Ok(());
        }
    }
}

/// O micro trailer mora na mesma pasta do manifesto, num MP4 pronto.
fn endereco_micro(mpd_url: &str) -> Option<String> {
    let base = mpd_url.split('?').next()?;
    Some(format!("{}/microtrailer.mp4", &base[..base.rfind('/')?]))
}

#[allow(clippy::too_many_arguments)]
fn play_micro(
    rt: &tokio::runtime::Runtime,
    client: &reqwest::Client,
    dir: &Path,
    mpd_url: &str,
    generation: u64,
    shared: &Shared,
    rx: &mpsc::Receiver<Cmd>,
    next: &mut Option<Cmd>,
) -> Result<(), String> {
    let mut path = dir.join(cache_name(mpd_url, "trecho.mp4"));
    if !path.exists() {
        match baixar_trecho(rt, client, mpd_url, &path, || shared.current(generation)) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            // Sem o trecho em alta, o micro trailer da loja (480p) ainda serve.
            Err(e) => {
                eprintln!("midia: trecho em alta: {e}");
                let url = endereco_micro(mpd_url).ok_or("endereço do manifesto")?;
                path = dir.join(cache_name(&url, "mp4"));
                if !path.exists() {
                    gravar(&path, &rt.block_on(get(client, &url, MAX_TRAILER))?)?;
                }
            }
        }
    }
    tocar(&path);
    loop {
        if decode_once(&path, generation, shared, rx, next, None, true)? {
            return Ok(());
        }
    }
}

fn gravar(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // Um nome por gravação: a captura da tela e a adiantada podem ser a mesma, ao mesmo tempo.
    static VEZ: AtomicU32 = AtomicU32::new(0);
    let tmp = path.with_extension(format!("{}.part", VEZ.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, bytes).map_err(|e| format!("disco: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("disco: {e}"))?;
    if let Some(dir) = path.parent() {
        podar(dir, CACHE_MAX);
    }
    Ok(())
}

/* O DISCO TEM TETO. Os trailers baixam sozinhos (o foco parado numa capa, o vídeo de fundo
 * da Home), de 20 a 160 MB cada, e sem teto a pasta crescia um trailer por jogo olhado,
 * para sempre: dezenas de gigas em semanas de uso. Passando do teto, saem os usados há
 * mais tempo (`tocar` marca o uso). */
const CACHE_MAX: u64 = 4 * 1024 * 1024 * 1024;
/// Um vídeo que ninguém vê há este tempo sai, mesmo com espaço sobrando.
const VALIDADE: Duration = Duration::from_secs(7 * 24 * 3600);

/// O arquivo é desta mídia (`cache_name`, ou a sobra de um `gravar` interrompido)? A pasta
/// é dividida com as artes da ficha, os logos e as marcas de falta, que não são daqui.
fn da_midia(nome: &str) -> bool {
    let Some((base, ext)) = nome.split_once('.') else { return false };
    base.len() == 16 && base.bytes().all(|b| b.is_ascii_hexdigit()) && (matches!(ext, "mp4" | "alta.mp4" | "trecho.mp4" | "som.mp4" | "jpg" | "part") || ext.ends_with(".part"))
}

/// Apaga os vídeos vencidos e, depois, os arquivos usados há mais tempo até o total caber
/// em `limite`.
fn podar(dir: &Path, limite: u64) {
    let Ok(entradas) = std::fs::read_dir(dir) else { return };
    let mut arquivos: Vec<(std::time::SystemTime, u64, PathBuf)> = entradas
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(da_midia))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let agora = std::time::SystemTime::now();
    arquivos.retain(|(usado, _, caminho)| {
        let vencido = caminho.extension().is_some_and(|e| e != "jpg") && agora.duration_since(*usado).is_ok_and(|d| d > VALIDADE);
        !(vencido && std::fs::remove_file(caminho).is_ok())
    });
    let mut total: u64 = arquivos.iter().map(|a| a.1).sum();
    if total <= limite {
        return;
    }
    arquivos.sort();
    for (_, tamanho, caminho) in arquivos {
        if total <= limite {
            break;
        }
        // Aberto pelo tocador agora: o Windows recusa, e ele fica.
        if std::fs::remove_file(&caminho).is_ok() {
            total -= tamanho;
        }
    }
}

/// Usado agora: vai para o fim da fila de `podar`.
fn tocar(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

/// Vários endereços ao mesmo tempo, na ordem pedida. `None`: chegou outro pedido, e o que
/// faltava é largado na hora (andar pela fileira não espera o vídeo de quem já passou).
fn baixar_juntos(rt: &tokio::runtime::Runtime, client: &reqwest::Client, urls: &[String], ainda: impl Fn() -> bool) -> Option<Vec<Result<Vec<u8>, String>>> {
    rt.block_on(async {
        let mut idas = tokio::task::JoinSet::new();
        for (n, url) in urls.iter().cloned().enumerate() {
            let client = client.clone();
            idas.spawn(async move { (n, get(&client, &url, MAX_TRAILER).await) });
        }
        let mut partes: Vec<Result<Vec<u8>, String>> = urls.iter().map(|_| Err("rede: não veio".into())).collect();
        while !idas.is_empty() {
            if !ainda() {
                return None;
            }
            if let Ok(Some(Ok((n, r)))) = tokio::time::timeout(Duration::from_millis(50), idas.join_next()).await {
                partes[n] = r;
            }
        }
        Some(partes)
    })
}

fn manifesto(rt: &tokio::runtime::Runtime, client: &reqwest::Client, mpd_url: &str) -> Result<String, String> {
    String::from_utf8(rt.block_on(get(client, mpd_url, 1024 * 1024))?).map_err(|_| "manifesto ilegível".into())
}

/// Uma faixa do trailer (vídeo ou som) inteira no disco. `false`: chegou outro pedido.
fn baixar_faixa(rt: &tokio::runtime::Runtime, client: &reqwest::Client, mpd_url: &str, tipo: &str, alta: bool, path: &Path, ainda: impl Fn() -> bool) -> Result<bool, String> {
    let mpd = manifesto(rt, client, mpd_url)?;
    let curto = attr(&mpd, "mediaPresentationDuration").and_then(iso_seconds).is_some_and(|s| s <= ALTA_ATE_S);
    let urls = dash_plan(&mpd, mpd_url, tipo, if alta && curto { ALTA.1 as u32 } else { H })?;
    let mut file = Vec::with_capacity(24 * 1024 * 1024);
    let mut n = 0;
    for lote in urls.chunks(6) {
        let Some(partes) = baixar_juntos(rt, client, lote, &ainda) else { return Ok(false) };
        for parte in partes {
            n += 1;
            match parte {
                Ok(parte) => file.extend_from_slice(&parte),
                // Um pedaço a mais no fim (duração arredondada para cima) pode não existir.
                Err(_) if n == urls.len() && n > 2 => break,
                Err(e) => return Err(e),
            }
        }
        if file.len() > MAX_TRAILER {
            return Err("trailer grande demais".into());
        }
    }
    gravar(path, &file)?;
    Ok(true)
}

/// Os pedaços do trailer que viram o fundo curto: quatro, espalhados, longe do começo (a
/// classificação etária) e do fim (o logotipo). `total` não conta o início, que é o zero.
fn pedacos_do_trecho(total: usize) -> Vec<usize> {
    if total <= 4 { (1..=total).collect() } else { (0..4).map(|k| 1 + total * (2 * k + 1) / 8).collect() }
}

/* O MICRO TRAILER DA LOJA TEM 854×480, e na TV 4K o fundo saía borrado. O manifesto do mesmo
 * trailer tem 1080p em pedaços de três segundos que se bastam: quatro deles dão os doze
 * segundos que o fundo mostra, por uns 9 MB, sem baixar o trailer inteiro. */
fn baixar_trecho(rt: &tokio::runtime::Runtime, client: &reqwest::Client, mpd_url: &str, path: &Path, ainda: impl Fn() -> bool) -> Result<bool, String> {
    let urls = dash_plan(&manifesto(rt, client, mpd_url)?, mpd_url, "video", ALTA.1 as u32)?;
    let pedidos: Vec<String> = std::iter::once(0).chain(pedacos_do_trecho(urls.len() - 1)).map(|i| urls[i].clone()).collect();
    let Some(partes) = baixar_juntos(rt, client, &pedidos, ainda) else { return Ok(false) };
    let mut file = Vec::new();
    for (n, parte) in partes.into_iter().enumerate() {
        match parte {
            Ok(parte) => file.extend_from_slice(&parte),
            // O último de um trailer curtinho pode não existir; os outros têm de vir.
            Err(_) if n + 1 == pedidos.len() && n > 1 => {}
            Err(e) => return Err(e),
        }
    }
    gravar(path, &file)?;
    Ok(true)
}

/// O tempo que falta num vídeo feito de trechos: entre um e outro o relógio dele salta, e o
/// fundo ficaria parado esperando. Devolve quanto descontar.
fn salto(antes: Option<i64>, ts: i64) -> i64 {
    antes.map_or(0, |a| if ts - a > 10_000_000 { ts - a - 166_667 } else { 0 })
}

/// Toca o arquivo uma vez. Devolve `true` se foi interrompido por outro pedido.
/// Com `sound`, o som desse arquivo (o próprio vídeo, ou a faixa à parte) sai junto.
/// Com `cobrir` (o fundo do PS5ish e do Xbox, em alta), o quadro enche a textura e a sobra é cortada, como o
/// `UniformToFill` do original; sem, entra inteiro, com barras.
fn decode_once(path: &Path, generation: u64, shared: &Shared, rx: &mpsc::Receiver<Cmd>, next: &mut Option<Cmd>, sound: Option<&Path>, cobrir: bool) -> Result<bool, String> {
    let mf = |e: windows::core::Error| format!("vídeo: {e}");
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 2).map_err(mf)?;
        let attrs = attrs.ok_or("vídeo: atributos")?;
        // Conversão de cor (YUV → RGB) e escala feitas pelo processador de vídeo do Windows.
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).map_err(mf)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs).map_err(mf)?;
        let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(mf)?;
        reader.SetStreamSelection(first_video, true).map_err(mf)?;
        // O tamanho e o giro gravados: o quadro entra inteiro, sem esticar.
        let native = reader.GetNativeMediaType(first_video, 0).map_err(mf)?;
        let native_size = native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(((W as u64) << 32) | H as u64);
        let (nw, nh) = ((native_size >> 32) as usize, (native_size & 0xffff_ffff) as usize);
        // O MF conta o giro no sentido anti-horário; para mostrar, gira-se no horário.
        let turn = (360 - native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360) % 360;
        let (dw, dh) = if turn % 180 == 90 { (nh, nw) } else { (nw, nh) };
        let cobrir = cobrir && turn == 0;
        let tela = if cobrir && (nw > W as usize || nh > H as usize) { ALTA } else { (W as usize, H as usize) };
        let folha = tela.0 * tela.1 * 4;
        let rect = if cobrir { cobre(dw, dh, tela) } else { fit(dw, dh, tela) };
        let wanted = MFCreateMediaType().map_err(mf)?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(mf)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(mf)?;
        // Sem giro, o processador do Windows já reduz com filtro bom; com giro, vem no
        // tamanho gravado e a cópia gira e reduz.
        let ask = if turn == 0 { (rect.2, rect.3) } else { (nw, nh) };
        wanted.SetUINT64(&MF_MT_FRAME_SIZE, ((ask.0 as u64) << 32) | ask.1 as u64).map_err(mf)?;
        reader.SetCurrentMediaType(first_video, None, &wanted).map_err(mf)?;
        let menor = poucas_threads(&reader, first_video, nw, nh);
        let actual = reader.GetCurrentMediaType(first_video).map_err(mf)?;
        let size = actual.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(((ask.0 as u64) << 32) | ask.1 as u64);
        let (fw, fh) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
        let default_stride = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(fw as i32 * 4);
        let place = Place { x0: rect.0, y0: rect.1, w: rect.2, h: rect.3, turn, tela };
        let _audio = sound.map(|som| crate::midia_som::Som::abrir(som, shared.paused.clone(), shared.volume.clone()));
        // A folha guardada são 3,7 MB a mais entre um quadro e outro: só onde as threads a menos
        // já devolveram muito mais que isso.
        let _tocando = (menor || tela == ALTA).then(|| Tocando::novo(shared, generation, folha));
        let mut started = Instant::now();
        let mut first_ts: Option<i64> = None;
        let mut antes: Option<i64> = None;
        loop {
            // Parado: o relógio do vídeo para junto (o som para sozinho).
            if shared.paused.load(Ordering::Acquire) {
                let parou = Instant::now();
                // Parado pode ficar por horas: a folha guardada não espera com ele.
                if let Ok(mut r) = shared.reuso.lock() {
                    r.livre = None;
                }
                while shared.paused.load(Ordering::Acquire) {
                    match rx.recv_timeout(Duration::from_millis(40)) {
                        Ok(cmd) => {
                            *next = Some(cmd);
                            return Ok(true);
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(true),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                started += parou.elapsed();
            }
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(first_video, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).map_err(mf)?;
            // Com erro o leitor não traz quadro nem fim: seguir lendo seria um laço sem fim.
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("o leitor de mídia parou com erro".into());
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(false);
            }
            let Some(sample) = sample else { continue };
            let t0 = first_ts.get_or_insert(ts);
            if cobrir {
                *t0 += salto(antes.replace(ts), ts);
            }
            let t0 = *t0;
            let due = started + Duration::from_nanos(((ts - t0).max(0) as u64) * 100);
            let now = Instant::now();
            // Atrasado demais (a máquina engasgou): este quadro não vale a cópia.
            if now > due + Duration::from_millis(120) {
                continue;
            }
            if due > now {
                match rx.recv_timeout(due - now) {
                    Ok(cmd) => {
                        *next = Some(cmd);
                        return Ok(true);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(true),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            if !shared.current(generation) {
                return Ok(true);
            }
            let buffer = sample.ConvertToContiguousBuffer().map_err(mf)?;
            let mut out = shared.folha(folha);
            if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
                let mut scan0 = std::ptr::null_mut();
                let mut pitch = 0i32;
                two_d.Lock2D(&mut scan0, &mut pitch).map_err(mf)?;
                copy_frame(scan0, pitch as isize, fw, fh, &mut out, place);
                let _ = two_d.Unlock2D();
            } else {
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut len)).map_err(mf)?;
                let stride = default_stride as isize;
                let start = if stride < 0 { ptr.offset((-stride) * (fh as isize - 1)) } else { ptr };
                if len as usize >= fw * fh * 4 {
                    copy_frame(start, stride, fw, fh, &mut out, place);
                } else {
                    out.fill(0);
                }
                let _ = buffer.Unlock();
            }
            shared.publish(generation, Quadro::da_tela(out, tela));
        }
    }
}

/* O DECODIFICADOR ABRE UMA THREAD POR NÚCLEO. Num processador de 16 são 16 threads e 50 MB para
 * um trailer de 720p, que gasta poucos milissegundos por quadro: a maior parte do trabalho era
 * uma acordar a outra. Com 4 sai o MESMO quadro, com menos processador. Vídeo maior que 720p (o
 * do WhatsApp pode ser qualquer um) fica como o Windows quiser: ali elas são precisas. */
const THREADS_DO_VIDEO: i32 = 4;

fn threads_do_video(w: usize, h: usize, nucleos: usize) -> Option<i32> {
    (w * h <= W as usize * H as usize && nucleos > THREADS_DO_VIDEO as usize).then_some(THREADS_DO_VIDEO)
}

/// Antes do primeiro quadro: depois dele o decodificador já abriu as threads. Sem suporte, fica
/// como estava. Devolve se o decodificador aceitou.
unsafe fn poucas_threads(reader: &IMFSourceReader, video: u32, w: usize, h: usize) -> bool {
    let nucleos = std::thread::available_parallelism().map_or(1, |n| n.get());
    let Some(threads) = threads_do_video(w, h, nucleos) else { return false };
    let Ok(ex) = reader.cast::<IMFSourceReaderEx>() else { return false };
    let mut aceitou = false;
    for i in 0..8 {
        let mut transform = None;
        if ex.GetTransformForStream(video, i, None, &mut transform).is_err() {
            break;
        }
        // Só o decodificador responde a isto; o conversor de cor passa direto.
        if let Some(api) = transform.and_then(|t| t.cast::<ICodecAPI>().ok()) {
            // Tem de ser o inteiro com sinal: com o sem sinal ele recusa.
            aceitou |= api.SetValue(&CODECAPI_AVDecNumWorkerThreads, &windows::core::VARIANT::from(threads)).is_ok();
        }
    }
    aceitou
}

/// Uma linha BGRX vira BGRA opaca numa passada só (copiar e depois acertar o alfa, byte a byte,
/// custava 0,8 ms por quadro).
unsafe fn copia_opaca(src: *const u8, row: &mut [u8]) {
    let src = std::slice::from_raw_parts(src, row.len());
    for (d, s) in row.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        d.copy_from_slice(&(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) | 0xff00_0000).to_le_bytes());
    }
}

/// Onde o quadro entra na textura, e quanto ele gira (graus, horário).
#[derive(Clone, Copy)]
struct Place {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    turn: u32,
    /// O tamanho da saída inteira.
    tela: (usize, usize),
}

/// Copia um quadro BGRX para o retângulo da saída (o resto fica preto). No
/// tamanho certo e sem giro, linha a linha; senão, pelo vizinho mais próximo.
unsafe fn copy_frame(scan0: *const u8, pitch: isize, fw: usize, fh: usize, out: &mut [u8], at: Place) {
    if scan0.is_null() || fw == 0 || fh == 0 || at.w == 0 || at.h == 0 {
        return;
    }
    let (tw, th) = at.tela;
    let passo = tw * 4;
    // Maior que a textura (`cobre`): só o meio dele entra.
    if at.turn == 0 && (at.w > tw || at.h > th) {
        let (cx, cy) = ((at.w - tw) / 2, (at.h - th) / 2);
        for y in 0..th {
            let sy = ((y + cy) * fh / at.h).min(fh - 1);
            let src = scan0.offset(pitch * sy as isize);
            let row = &mut out[y * passo..y * passo + tw * 4];
            if fw == at.w {
                copia_opaca(src.add(cx * 4), row);
            } else {
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let sx = ((x + cx) * fw / at.w).min(fw - 1);
                    std::ptr::copy_nonoverlapping(src.add(sx * 4), px.as_mut_ptr(), 4);
                    px[3] = 255;
                }
            }
        }
        return;
    }
    if at.turn == 0 && fw == at.w && fh == at.h {
        for y in 0..fh {
            let src = scan0.offset(pitch * y as isize);
            let row = &mut out[(at.y0 + y) * passo + at.x0 * 4..(at.y0 + y) * passo + (at.x0 + fw) * 4];
            copia_opaca(src, row);
        }
        return;
    }
    for y in 0..at.h {
        for x in 0..at.w {
            // (u, v) no quadro mostrado → (sx, sy) no quadro gravado.
            let (sx, sy) = match at.turn {
                90 => (y * fw / at.h, fh - 1 - (x * fh / at.w).min(fh - 1)),
                180 => (fw - 1 - (x * fw / at.w).min(fw - 1), fh - 1 - (y * fh / at.h).min(fh - 1)),
                270 => (fw - 1 - (y * fw / at.h).min(fw - 1), x * fh / at.w),
                _ => (x * fw / at.w, y * fh / at.h),
            };
            let (sx, sy) = (sx.min(fw - 1), sy.min(fh - 1));
            let dst = (at.y0 + y) * passo + (at.x0 + x) * 4;
            std::ptr::copy_nonoverlapping(scan0.offset(pitch * sy as isize).add(sx * 4), out.as_mut_ptr().add(dst), 4);
            out[dst + 3] = 255;
        }
    }
}

/* ------------------------------------------------------------------ */
/* A textura na placa                                                 */
/* ------------------------------------------------------------------ */

/// Uma textura BGRA e o buffer de envio dela, mapeado de vez. O laço
/// espera a placa no fim de todo quadro, então um buffer só nunca é sobrescrito
/// enquanto a placa ainda lê dele.
pub struct MediaTexture {
    texture: ID3D12Resource,
    /// `None` depois de `soltar_envio`: a textura fica, a memória de envio sai.
    upload: Option<ID3D12Resource>,
    mapped: *mut u8,
    w: u32,
    h: u32,
}

impl MediaTexture {
    /// Põe um quadro na vaga; se o tamanho mudou, a textura é refeita. A placa já terminou
    /// os quadros anteriores (o laço espera), então a de antes pode sair.
    pub unsafe fn subir(vaga: &mut Option<Self>, device: &ID3D12Device, srv: D3D12_CPU_DESCRIPTOR_HANDLE, cmd: &ID3D12GraphicsCommandList, bgra: &[u8], w: u32, h: u32) -> bool {
        if vaga.as_ref().is_none_or(|t| (t.w, t.h) != (w, h)) {
            match Self::new(device, srv, w, h) {
                Ok(nova) => *vaga = Some(nova),
                Err(e) => {
                    eprintln!("midia: textura de {w}x{h}: {e}");
                    return false;
                }
            }
        }
        if let Some(t) = vaga {
            t.upload(cmd, bgra);
        }
        true
    }

    /// O envio exige linhas alinhadas em 256 bytes: na largura que não é múltipla de 64,
    /// cada linha leva uma sobra.
    fn passo(w: u32) -> u32 {
        (w * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
    }

    pub unsafe fn new(device: &ID3D12Device, srv: D3D12_CPU_DESCRIPTOR_HANDLE, w: u32, h: u32) -> windows::core::Result<Self> {
        let mut texture: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            D3D12_HEAP_FLAG_NONE,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: w as u64,
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                ..Default::default()
            },
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            None,
            &mut texture,
        )?;
        let texture = texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        device.CreateShaderResourceView(
            &texture,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            }),
            srv,
        );
        let upload = crate::create_upload_buffer(device, Self::passo(w) as u64 * h as u64)?;
        let mut mapped = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut mapped))?;
        Ok(Self { texture, upload: Some(upload), mapped: mapped as *mut u8, w, h })
    }

    /// Copia um quadro BGRA de W×H para a textura, na lista de comandos do quadro.
    pub unsafe fn upload(&mut self, cmd: &ID3D12GraphicsCommandList, bgra: &[u8]) {
        let bytes = (self.w * 4 * self.h) as usize;
        let Some(upload) = self.upload.as_ref() else { return };
        if bgra.len() < bytes || self.mapped.is_null() {
            return;
        }
        let (linha, passo) = ((self.w * 4) as usize, Self::passo(self.w) as usize);
        if linha == passo {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), self.mapped, bytes);
        } else {
            for y in 0..self.h as usize {
                std::ptr::copy_nonoverlapping(bgra.as_ptr().add(y * linha), self.mapped.add(y * passo), linha);
            }
        }
        cmd.ResourceBarrier(&[crate::barrier(&self.texture, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(upload.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_B8G8R8A8_UNORM, Width: self.w, Height: self.h, Depth: 1, RowPitch: Self::passo(self.w) },
                },
            },
        };
        let destination = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(self.texture.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        cmd.CopyTextureRegion(&destination, 0, 0, 0, &source, None);
        // As duas referências do COM saem aqui; `ManuallyDrop` não as solta sozinho.
        let _ = std::mem::ManuallyDrop::into_inner(source.pResource);
        let _ = std::mem::ManuallyDrop::into_inner(destination.pResource);
        cmd.ResourceBarrier(&[crate::barrier(&self.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
    }

    /// Para a textura que sobe uma vez só: devolve a memória de envio. Só depois que a placa
    /// terminou o quadro da cópia (o laço espera a placa a cada quadro).
    pub unsafe fn soltar_envio(&mut self) {
        if let Some(upload) = self.upload.take() {
            upload.Unmap(0, None);
        }
        self.mapped = std::ptr::null_mut();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TELA: (usize, usize) = (W as usize, H as usize);

    #[test]
    fn manifesto_do_xbox_com_linha_do_tempo() {
        let mpd = r#"<MPD mediaPresentationDuration="PT32.199S"><Period>
<AdaptationSet contentType="video" mimeType="video/mp4">
<Representation id="2" bandwidth="1" width="1280" height="720" codecs="avc1">
<SegmentTemplate media="Video/2/segment_$Number$.cmfv" initialization="Video/2/init.cmfi" timescale="1000">
<SegmentTimeline><S t="0" d="7000" r="3"/><S t="28000" d="4199"/></SegmentTimeline></SegmentTemplate></Representation>
</AdaptationSet></Period></MPD>"#;
        let urls = dash_plan(mpd, "https://cdn.trailers.xboxservices.com/x/manifest.mpd", "video", H).unwrap();
        assert_eq!(urls.len(), 6, "o início e 5 pedaços");
        assert_eq!(urls[0], "https://cdn.trailers.xboxservices.com/x/Video/2/init.cmfi");
        assert_eq!(urls[1], "https://cdn.trailers.xboxservices.com/x/Video/2/segment_1.cmfv");
        assert_eq!(urls[5], "https://cdn.trailers.xboxservices.com/x/Video/2/segment_5.cmfv");
    }

    #[test]
    fn dash_plan_picks_720p_and_numbers_the_chunks() {
        let mpd = r#"<MPD mediaPresentationDuration="PT49.6S"><Period>
<AdaptationSet id="0" contentType="video">
<Representation id="0" width="1920" height="1080"><SegmentTemplate timescale="1000000" duration="3000000" initialization="dash_h264/init-stream$RepresentationID$.m4s" media="dash_h264/chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"></SegmentTemplate></Representation>
<Representation id="1" width="1280" height="720"><SegmentTemplate timescale="1000000" duration="3000000" initialization="dash_h264/init-stream$RepresentationID$.m4s" media="dash_h264/chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"></SegmentTemplate></Representation>
</AdaptationSet><AdaptationSet id="1" contentType="audio"></AdaptationSet></Period></MPD>"#;
        let urls = dash_plan(mpd, "https://v.example/t/1/dash_h264.mpd?t=9", "video", H).unwrap();
        assert_eq!(urls[0], "https://v.example/t/1/dash_h264/init-stream1.m4s");
        assert_eq!(urls[1], "https://v.example/t/1/dash_h264/chunk-stream1-00001.m4s");
        assert_eq!(urls.len(), 1 + 17);
        assert_eq!(urls[17], "https://v.example/t/1/dash_h264/chunk-stream1-00017.m4s");
    }

    #[test]
    fn o_video_de_fundo_enche_a_tela_e_corta_a_sobra() {
        for (w, h) in [(1920, 1080), (600, 338), (2560, 1080), (640, 480), (720, 1280)] {
            let (_, _, tw, th) = cobre(w, h, TELA);
            assert!(tw >= W as usize && th >= H as usize && (tw == W as usize || th == H as usize), "{w}x{h}: {tw}x{th}");
        }
        assert_eq!(cobre(1920, 1080, TELA), (0, 0, W as usize, H as usize));
        // Cada coluna com a sua cor: nenhuma borda preta, e o meio continua no meio.
        let (_, _, tw, th) = cobre(2560, 1080, TELA);
        let quadro: Vec<u8> = (0..tw * th).flat_map(|i| [10 + ((i % tw) * 200 / tw) as u8, 50, 60, 0]).collect();
        let mut out = vec![0u8; PITCH * H as usize];
        unsafe { copy_frame(quadro.as_ptr(), tw as isize * 4, tw, th, &mut out, Place { x0: 0, y0: 0, w: tw, h: th, turn: 0, tela: TELA }) };
        let em = |x: usize, y: usize| out[y * PITCH + x * 4];
        assert!(em(0, 0) > 10 && em(W as usize - 1, H as usize - 1) > em(0, 0));
        assert!((em(W as usize / 2, 300) as i32 - 110).abs() <= 1);
    }

    /// A cópia numa passada é a mesma de antes (copiar a linha e acertar o alfa de cada ponto),
    /// em qualquer largura, e não toca fora do retângulo.
    #[test]
    fn a_copia_opaca_e_a_mesma_de_antes() {
        for (w, h) in [(854usize, 480usize), (1280, 720), (434, 244), (2, 2), (1280, 536)] {
            let quadro: Vec<u8> = (0..w * h * 4).map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes()[3]).collect();
            let r = Place { x0: (W as usize - w) / 2, y0: (H as usize - h) / 2, w, h, turn: 0, tela: TELA };
            let mut antes = vec![7u8; PITCH * H as usize];
            for y in 0..h {
                let de = (r.y0 + y) * PITCH + r.x0 * 4;
                antes[de..de + w * 4].copy_from_slice(&quadro[y * w * 4..(y + 1) * w * 4]);
                antes[de..de + w * 4].chunks_exact_mut(4).for_each(|p| p[3] = 255);
            }
            let mut agora = vec![7u8; PITCH * H as usize];
            unsafe { copy_frame(quadro.as_ptr(), w as isize * 4, w, h, &mut agora, r) };
            assert!(antes == agora, "{w}x{h}");
        }
    }

    /// O quadro usado volta só para o vídeo de onde veio, um por vez, e nada fica guardado
    /// depois que o vídeo sai.
    #[test]
    fn a_folha_do_video_volta_so_para_ele() {
        let p = Player { tx: mpsc::channel().0, shared: Arc::new(Shared { frame: Mutex::new(None), reuso: Default::default(), status: AtomicU8::new(0), generation: AtomicU64::new(3), paused: Default::default(), volume: Arc::new(AtomicU32::new(0)) }), current: None, vizinhas: Vec::new(), adianta: None };
        let s = &p.shared;
        let livre = || s.reuso.lock().unwrap().livre.as_ref().map(|b| b.as_ptr() as usize);
        // Uma foto, sem vídeo tocando: a memória dela é solta.
        p.devolver(Quadro::de_video(vec![1; PITCH * H as usize]));
        assert!(livre().is_none());
        {
            let _t = Tocando::novo(s, 3, PITCH * H as usize);
            let a = s.folha(PITCH * H as usize);
            assert!(a.len() == PITCH * H as usize && a.iter().all(|v| *v == 0), "a primeira é toda preta");
            let onde = a.as_ptr() as usize;
            s.publish(3, Quadro::de_video(a));
            p.devolver(p.take().unwrap());
            assert_eq!(livre(), Some(onde));
            // Um só fica: o segundo devolvido é solto.
            p.devolver(Quadro::de_video(vec![2; PITCH * H as usize]));
            assert_eq!(livre(), Some(onde));
            let b = s.folha(PITCH * H as usize);
            assert_eq!(b.as_ptr() as usize, onde);
            // Publicado por cima de um que a tela não leu: o não lido volta sem passar por ela.
            s.publish(3, Quadro::de_video(b));
            s.publish(3, Quadro::de_video(vec![0; PITCH * H as usize]));
            assert_eq!(livre(), Some(onde));
            // De outro vídeo, ou de outro tamanho (uma captura): não serve.
            s.folha(PITCH * H as usize);
            s.devolver(2, Quadro::de_video(vec![0; PITCH * H as usize]));
            p.devolver(Quadro { bgra: vec![0; 64], w: 4, h: 4 });
            assert!(livre().is_none());
            p.devolver(p.take().unwrap());
            assert!(livre().is_some());
        }
        assert!(livre().is_none(), "acabou o vídeo, acabou a folha");
    }

    /// Com poucas threads saem os mesmos quadros, byte a byte, no mesmo tempo do vídeo.
    #[test]
    fn as_poucas_threads_nao_mudam_nenhum_quadro() {
        let video = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/notifications/galeria-rune.mp4");
        let quadros = |poucas: bool| unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1).unwrap();
            let attrs = attrs.unwrap();
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).unwrap();
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(video.as_os_str()), &attrs).unwrap();
            let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).unwrap();
            reader.SetStreamSelection(v, true).unwrap();
            let tipo = MFCreateMediaType().unwrap();
            tipo.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
            tipo.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
            reader.SetCurrentMediaType(v, None, &tipo).unwrap();
            if poucas && std::thread::available_parallelism().is_ok_and(|n| n.get() > THREADS_DO_VIDEO as usize) {
                assert!(poucas_threads(&reader, v, W as usize, H as usize), "o decodificador recusou");
            }
            let mut saida = Vec::new();
            loop {
                let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                reader.ReadSample(v, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).unwrap();
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return saida;
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut p, None, Some(&mut n)).unwrap();
                let soma = std::slice::from_raw_parts(p, n as usize).chunks_exact(8).fold(0u64, |h, b| (h ^ u64::from_le_bytes(b.try_into().unwrap())).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23));
                let _ = buffer.Unlock();
                saida.push((ts, soma));
            }
        };
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        }
        let (antes, agora) = (quadros(false), quadros(true));
        assert!(antes.len() > 100 && antes == agora, "{} e {} quadros", antes.len(), agora.len());
        unsafe { let _ = MFShutdown(); }
    }

    #[test]
    fn so_o_video_pequeno_tem_poucas_threads() {
        assert_eq!(threads_do_video(1280, 720, 16), Some(THREADS_DO_VIDEO));
        assert_eq!(threads_do_video(854, 480, 6), Some(THREADS_DO_VIDEO));
        // Maior que 720p, ou processador que já abriria poucas: como o Windows quiser.
        assert_eq!(threads_do_video(1920, 1080, 16), None);
        assert_eq!(threads_do_video(1280, 720, 4), None);
    }

    #[test]
    fn o_som_e_o_micro_trailer_saem_do_mesmo_manifesto() {
        let mpd = r#"<MPD mediaPresentationDuration="PT5S"><AdaptationSet id="0" contentType="video"></AdaptationSet>
<AdaptationSet id="1" contentType="audio"><Representation id="4" bandwidth="128000"><SegmentTemplate timescale="1" duration="3" initialization="dash_h264/init-stream$RepresentationID$.m4s" media="dash_h264/chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"></SegmentTemplate></Representation></AdaptationSet></MPD>"#;
        let url = "https://v.example/t/1/dash_h264.mpd?t=9";
        let urls = dash_plan(mpd, url, "audio", H).unwrap();
        assert_eq!(urls, ["https://v.example/t/1/dash_h264/init-stream4.m4s", "https://v.example/t/1/dash_h264/chunk-stream4-00001.m4s", "https://v.example/t/1/dash_h264/chunk-stream4-00002.m4s"]);
        assert_eq!(endereco_micro(url).as_deref(), Some("https://v.example/t/1/microtrailer.mp4"));
    }

    /// O fundo pede 1080p, e o trecho fica no miolo do trailer.
    #[test]
    fn o_fundo_e_em_alta_e_do_miolo_do_trailer() {
        let rep = |id: u32, h: u32| format!(r#"<Representation id="{id}" height="{h}"><SegmentTemplate timescale="1" duration="3" initialization="i$RepresentationID$" media="c$RepresentationID$-$Number$"></SegmentTemplate></Representation>"#);
        let mpd = format!(r#"<MPD mediaPresentationDuration="PT30S"><AdaptationSet contentType="video">{}{}{}</AdaptationSet></MPD>"#, rep(0, 1080), rep(1, 720), rep(2, 480));
        let u = |alvo| dash_plan(&mpd, "https://v/a.mpd", "video", alvo).unwrap()[0].clone();
        assert_eq!((u(1080), u(720)), ("https://v/i0".into(), "https://v/i1".into()));
        assert_eq!(pedacos_do_trecho(10), [2, 4, 7, 9]);
        assert_eq!(pedacos_do_trecho(3), [1, 2, 3]);
        for n in 1..=160 {
            let p = pedacos_do_trecho(n);
            assert!(p.windows(2).all(|w| w[0] < w[1]) && *p.last().unwrap() <= n && p[0] >= 1, "{n}: {p:?}");
        }
        // De um trecho ao outro não há espera; dentro dele, o relógio é o do vídeo.
        assert_eq!((salto(None, 60_000_000), salto(Some(0), 333_333), salto(Some(0), 120_000_000)), (0, 0, 119_833_333));
    }

    /// Trailers de verdade, do download ao quadro: `-- --ignored fundo_em_alta_de_verdade --nocapture`.
    #[test]
    #[ignore]
    fn fundo_em_alta_de_verdade() {
        let cpu = || unsafe {
            use windows::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
            let mut t = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut t;
            GetProcessTimes(GetCurrentProcess(), a, b, c, d).unwrap();
            [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4).sum::<f64>()
        };
        let mut p = Player::start();
        for url in std::env::var("FUNDOS").unwrap().split_whitespace() {
            for item in [Item::Micro(url.into()), Item::TrailerSom(url.into())] {
                p.set_volume(0.0);
                let ini = Instant::now();
                p.show(Some(item.clone()));
                let mut chegadas: Vec<Instant> = Vec::new();
                let (mut tam, mut c0) = ((0, 0), 0.0);
                while chegadas.first().map_or(ini.elapsed().as_secs() < 60, |t| t.elapsed().as_secs_f32() < 14.0) && p.status() != Status::Failed {
                    if let Some(q) = p.take() {
                        if chegadas.is_empty() { c0 = cpu(); }
                        chegadas.push(Instant::now());
                        tam = (q.w, q.h);
                        if chegadas.len() == 200 {
                            if let Ok(d) = std::env::var("FUNDOS_FOTOS") { std::fs::write(format!("{d}/{}-{}.bgra", cache_name(url, "x"), matches!(item, Item::Micro(_))), &q.bgra).unwrap(); }
                        }
                        p.devolver(q);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                let maior = chegadas.windows(2).map(|w| (w[1] - w[0]).as_millis()).max().unwrap_or(0);
                let nome = if matches!(item, Item::Micro(_)) { "trecho" } else { "trailer" };
                println!("{nome}: {tam:?} primeiro {:?} ms, {:.1} q/s, maior espera {maior} ms, {:.0}% de um nucleo", chegadas.first().map(|t| (*t - ini).as_millis()), chegadas.len() as f64 / 14.0, (cpu() - c0) / 140.0);
                assert!(!chegadas.is_empty());
            }
        }
    }

    #[test]
    fn iso_durations() {
        assert_eq!(iso_seconds("PT49.6S"), Some(49.6));
        assert_eq!(iso_seconds("PT1M2S"), Some(62.0));
        assert_eq!(iso_seconds("PT1H0M0S"), Some(3600.0));
    }

    /// Manifesto torto (a duração colada numa letra acentuada) não derruba o programa.
    #[test]
    fn manifesto_torto_nao_derruba() {
        assert!(dash_plan("émediaPresentationDuration=\"PT5S\"", "https://v.example/a.mpd", "video", H).is_err());
        assert!(dash_plan("mediaPresentationDuration=\"PT5S\"", "https://v.example/a.mpd", "video", H).is_err());
    }

    /// A pasta da mídia cabe no teto, os usados há mais tempo saem primeiro, e o que não é
    /// desta mídia (as artes da ficha, os logos, as marcas) nunca é apagado.
    #[test]
    fn a_imagem_de_antes_espera_a_nova_na_mesma_ficha() {
        let t = Instant::now();
        let mut p = Palco::default();
        // A primeira da ficha não tem ninguém para esperar.
        assert!(!p.mudou(10, false, t));
        assert!(!p.chegou() && p.vaga == 0);
        // RB: a de antes fica, e a nova sobe na outra vaga, uma vez só.
        assert!(p.mudou(10, true, t));
        assert!(p.pode_receber(false));
        assert!(p.chegou() && p.vaga == 1);
        // Os quadros seguintes do trailer reescrevem a mesma vaga, mesmo com a passagem andando.
        assert!(p.pode_receber(true) && !p.chegou() && p.vaga == 1);
        // RB de novo no meio da passagem: a vaga que ainda some na tela não é reescrita.
        assert!(p.mudou(10, true, t));
        assert!(!p.pode_receber(true) && p.pode_receber(false));
        // A nova não veio: a de antes sai uma vez, e a próxima acende do zero.
        assert!(p.falhou() && !p.falhou());
        assert!(!p.mudou(10, false, t));
        assert!(!p.chegou());
        // Outro jogo, ou a saída da ficha: nunca a imagem do anterior.
        assert!(!p.mudou(20, true, t));
        assert!(!p.mudou(0, true, t) && !p.mudou(0, true, t));
    }

    #[test]
    fn so_a_troca_demorada_avisa_que_carrega() {
        let t = Instant::now();
        let mut p = Palco::default();
        p.mudou(10, false, t);
        assert!(p.prazo().is_none() && !p.demora(t + DEMORA * 2), "sem imagem na tela, o aviso é imediato e não é daqui");
        p.mudou(10, true, t);
        assert!(!p.demora(t) && p.demora(t + DEMORA) && p.prazo() == Some(t + DEMORA));
        p.chegou();
        assert!(!p.demora(t + DEMORA) && p.prazo().is_none());
    }

    #[test]
    fn a_captura_fica_na_proporcao_dela() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        // BMP de 24 bits, sem compressão: (largura, altura) → o que sobe à placa.
        let bmp = |w: u32, h: u32| {
            let linha = (w * 3).next_multiple_of(4);
            let mut b = Vec::new();
            b.extend(b"BM");
            for v in [54 + linha * h, 0, 54, 40, w, h] { b.extend(v.to_le_bytes()); }
            b.extend([1, 0, 24, 0]);
            for v in [0, linha * h, 2835, 2835, 0, 0] { b.extend(v.to_le_bytes()); }
            // Azul no BMP é o primeiro byte, como no BGRA que sai.
            b.extend((0..h).flat_map(|_| (0..linha).map(|x| if x < w * 3 { [200u8, 100, 50][x as usize % 3] } else { 0 })));
            b
        };
        for ((w, h), esperado) in [((640, 480), (640, 480)), ((256, 384), (256, 384)), ((1920, 1080), (1920, 1080)), ((3840, 2160), (1920, 1080)), ((1001, 333), (1001, 333))] {
            let q = abrir_captura(&bmp(w, h)).unwrap();
            assert_eq!((q.w, q.h), esperado, "{w}x{h}");
            assert_eq!(q.bgra.len(), (q.w * q.h * 4) as usize);
            assert_eq!(&q.bgra[..3], &[200, 100, 50]);
        }
        assert!(abrir_captura(b"nada").is_err());
        assert_eq!((MediaTexture::passo(1280), MediaTexture::passo(1001)), (5120, 4096));
    }

    #[test]
    fn o_cache_da_midia_tem_teto() {
        assert!(da_midia(&cache_name("https://x/a.mpd", "mp4")));
        assert!(da_midia(&cache_name("https://x/a.mpd", "som.mp4")));
        assert!(da_midia(&cache_name("https://x/a.jpg", "jpg")));
        assert!(da_midia("0123456789abcdef.som.part"));
        assert!(!da_midia("arte-570.jpg") && !da_midia("logo-7.png") && !da_midia("0123456789abcdef.semcapa"));

        let dir = std::env::temp_dir().join(format!("vitrine-teste-midia-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let agora = std::time::SystemTime::now();
        let arquivo = |nome: &str, idade_s: u64| {
            let p = dir.join(nome);
            std::fs::write(&p, vec![0u8; 100]).unwrap();
            std::fs::File::options().append(true).open(&p).unwrap().set_modified(agora - Duration::from_secs(idade_s)).unwrap();
            p
        };
        let velho = arquivo("000000000000000a.mp4", 300);
        let meio = arquivo("000000000000000b.jpg", 200);
        let novo = arquivo("000000000000000c.mp4", 100);
        let arte = arquivo("arte-570.jpg", 900);
        // Usado agora: o mais velho vira o mais novo.
        tocar(&velho);
        podar(&dir, 250);
        assert!(velho.exists() && novo.exists() && !meio.exists() && arte.exists());
        // Sete dias sem ninguém ver: o vídeo sai mesmo cabendo; a captura e a arte ficam.
        let dia = 24 * 3600;
        let (vencido, trecho) = (arquivo("000000000000000d.alta.mp4", 7 * dia + 60), arquivo("000000000000000e.trecho.mp4", 8 * dia));
        let (quase, foto) = (arquivo("000000000000000f.trecho.mp4", 7 * dia - 60), arquivo("00000000000000aa.jpg", 30 * dia));
        podar(&dir, 1000);
        assert!(!vencido.exists() && !trecho.exists() && quase.exists() && foto.exists() && arte.exists());
        assert!(velho.exists() && novo.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
pub(crate) fn plano_para_teste(mpd: &str, url: &str) -> Vec<String> {
    dash_plan(mpd, url, "video", H).unwrap_or_default()
}
