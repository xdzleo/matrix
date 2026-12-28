//! O PEDIDO DE UM ÍCONE PERTO DO RELÓGIO, como ele viaja, e a lista que se faz deles. Sem janela
//! nenhuma: quem recebe é `bandeja`.
//!
//! O FORMATO (medido no Windows 11 26200, com o `Shell_NotifyIconW` de verdade de um programa de 32 e
//! de um de 64 bits): assinatura, o que fazer e um `NOTIFYICONDATAW` sempre de 32 bits, qualquer que
//! seja a versão que o programa usou; depois dele vem mais coisa, que não se lê.
//!
//! TUDO AQUI É DADO DE OUTRO PROCESSO: nada é lido fora do que chegou, e o texto e a quantidade têm limite.
//! O texto dos balões é da pessoa: por isso nada daqui tem `Debug`.
use std::sync::Arc;

pub const ASSINATURA: u32 = 0x3475_3423;
pub const JUNTAR: u32 = 0;
pub const MUDAR: u32 = 1;
pub const TIRAR: u32 = 2;
pub const FOCO: u32 = 3;
pub const VERSAO: u32 = 4;

const COM_AVISO: u32 = 0x01;
pub const COM_ICONE: u32 = 0x02;
const COM_DICA: u32 = 0x04;
const COM_ESTADO: u32 = 0x08;
const COM_BALAO: u32 = 0x10;
const COM_GUID: u32 = 0x20;
const MOSTRA_DICA: u32 = 0x80;
const ESCONDIDO: u32 = 1;

/// Mais do que isto é um programa com defeito, e não uma bandeja.
const MAXIMO: usize = 200;

/// Onde cada campo está, a partir do começo do que chegou.
mod em {
    pub const DICA: usize = 32;
    pub const ESTADO: usize = 288;
    pub const TEXTO: usize = 296;
    pub const VERSAO: usize = 808;
    pub const TITULO: usize = 812;
    pub const TIPO: usize = 940;
    pub const GUID: usize = 944;
    pub const FIM: usize = 964;
}

fn u32_em(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

fn guid_em(b: &[u8], o: usize) -> Option<u128> {
    b.get(o..o + 16).map(|v| v.iter().rev().fold(0, |s, x| s << 8 | *x as u128))
}

/// O texto até o zero, sem controles (a quebra de linha fica).
fn texto_em(b: &[u8], o: usize, max: usize) -> String {
    let u: Vec<u16> = b.get(o..o + max * 2).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u).chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// Alça de janela ou de ícone: viaja em 32 bits, e o sinal se estende.
fn alca(v: u32) -> usize {
    v as i32 as isize as usize
}

pub struct Pedido {
    pub fazer: u32,
    pub janela: usize,
    pub uid: u32,
    pub marcas: u32,
    aviso: u32,
    pub icone: usize,
    dica: String,
    estado: (u32, u32),
    titulo: String,
    texto: String,
    versao: u32,
    tipo: u32,
    guid: u128,
}

impl Pedido {
    pub fn guid(&self) -> u128 {
        self.guid
    }
    pub fn tem_balao(&self) -> bool {
        self.fazer <= MUDAR && self.marcas & COM_BALAO != 0
    }
}

/// O mesmo pedido, sem o balão.
pub fn sem_balao(b: &mut [u8]) {
    if let Some(m) = u32_em(b, 20) {
        b[20..24].copy_from_slice(&(m & !COM_BALAO).to_le_bytes());
    }
}

pub fn ler(b: &[u8]) -> Option<Pedido> {
    if b.len() < em::FIM || u32_em(b, 0)? != ASSINATURA {
        return None;
    }
    let marcas = u32_em(b, 20)?;
    Some(Pedido {
        fazer: u32_em(b, 4)?,
        janela: alca(u32_em(b, 12)?),
        uid: u32_em(b, 16)?,
        marcas,
        aviso: u32_em(b, 24)?,
        icone: alca(u32_em(b, 28)?),
        dica: texto_em(b, em::DICA, 128),
        estado: (u32_em(b, em::ESTADO)?, u32_em(b, em::ESTADO + 4)?),
        texto: texto_em(b, em::TEXTO, 256),
        versao: u32_em(b, em::VERSAO)?,
        titulo: texto_em(b, em::TITULO, 64),
        tipo: u32_em(b, em::TIPO)?,
        guid: if marcas & COM_GUID != 0 { guid_em(b, em::GUID)? } else { 0 },
    })
}

/// "Onde está o meu ícone?" (`Shell_NotifyIconGetRect`): ele pergunta o tamanho (2) e o canto (1).
pub struct Onde {
    pub o_que: u32,
    pub janela: usize,
    pub uid: u32,
    pub guid: u128,
}

pub fn ler_onde(b: &[u8]) -> Option<Onde> {
    (u32_em(b, 0)? == ASSINATURA).then_some(())?;
    Some(Onde { o_que: u32_em(b, 4)?, janela: alca(u32_em(b, 16)?), uid: u32_em(b, 20)?, guid: guid_em(b, 24)? })
}

/// Os pontos do ícone, com a cor já multiplicada pelo alfa.
#[derive(PartialEq)]
pub struct Imagem {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone)]
pub struct Icone {
    /// Quem ele é aqui dentro, enquanto existir.
    pub id: u32,
    pub janela: usize,
    pub pid: u32,
    pub uid: u32,
    pub guid: u128,
    /// A mensagem que o dono quer receber; 0: nenhuma.
    pub aviso: u32,
    pub versao: u32,
    pub dica: String,
    pub mostra_dica: bool,
    escondido: bool,
    pub imagem: Option<Arc<Imagem>>,
}

impl Icone {
    /// O dono desenha a dica dele (só da versão 4 em diante, sem pedir a comum)?
    pub fn dica_do_dono(&self) -> bool {
        self.versao >= 4 && !self.mostra_dica
    }
}

/// Um balão antigo: um programa avisando alguma coisa.
#[derive(Clone)]
pub struct Balao {
    pub icone: u32,
    pub titulo: String,
    pub texto: String,
    /// 1 informação, 2 cuidado, 3 erro.
    pub tipo: u32,
}

#[derive(Default)]
pub struct Efeito {
    /// O pedido fazia sentido: é a resposta quando não há Explorer para responder.
    pub aceito: bool,
    /// O ícone não estava na lista.
    pub novo: bool,
    /// Algo que se vê mudou.
    pub mudou: bool,
    pub balao: Option<Balao>,
    /// O programa retirou o balão deste ícone.
    pub calou: Option<u32>,
}

#[derive(Default)]
pub struct Lista {
    todos: Vec<Icone>,
    proximo: u32,
}

/// Volume, rede, bateria e central: são do Windows, e o Matrix já tem os dele.
fn do_windows(guid: u128) -> bool {
    // {7820AE73-23E3-4229-82C1-E41CB67D5B9C} a ...76: só o primeiro campo muda.
    (0x7820_AE73..=0x7820_AE76).contains(&(guid as u32)) && guid >> 32 == 0x9C5B_7DB6_1CE4_C182_4229_23E3
}

impl Lista {
    fn achar(&self, janela: usize, uid: u32, guid: u128) -> Option<usize> {
        if guid != 0 {
            return self.todos.iter().position(|i| i.guid == guid);
        }
        self.todos.iter().position(|i| i.janela == janela && i.uid == uid)
    }

    pub fn conhece(&self, p: &Pedido) -> bool {
        self.achar(p.janela, p.uid, p.guid).is_some()
    }

    pub fn quem(&self, o: &Onde) -> Option<u32> {
        self.achar(o.janela, o.uid, o.guid).map(|i| self.todos[i].id)
    }

    pub fn pegar(&self, id: u32) -> Option<&Icone> {
        self.todos.iter().find(|i| i.id == id)
    }

    /// `imagem`: `None`, o ícone que veio não pôde ser lido. `pid`: o dono da janela; 0, ela não existe.
    pub fn aplicar(&mut self, p: &Pedido, pid: u32, imagem: Option<Imagem>) -> Efeito {
        let achado = self.achar(p.janela, p.uid, p.guid);
        let mut e = Efeito { novo: achado.is_none(), ..Default::default() };
        match p.fazer {
            TIRAR => {
                if let Some(i) = achado {
                    e.calou = Some(self.todos.remove(i).id);
                    (e.aceito, e.mudou) = (true, true);
                }
                return e;
            }
            FOCO => {
                e.aceito = achado.is_some();
                return e;
            }
            VERSAO => {
                if let Some(i) = achado {
                    self.todos[i].versao = if matches!(p.versao, 3 | 4) { p.versao } else { 0 };
                    e.aceito = true;
                }
                return e;
            }
            JUNTAR | MUDAR => {}
            _ => return e,
        }
        /* MUDAR TAMBÉM JUNTA: o programa que já estava aberto antes do Matrix só manda mudanças, e o
         * Explorer, que o conhece, as aceita. */
        let i = match achado {
            Some(i) => i,
            None if pid == 0 || self.todos.len() >= MAXIMO => return Efeito::default(),
            None => {
                self.proximo = self.proximo.wrapping_add(1).max(1);
                self.todos.push(Icone { id: self.proximo, janela: p.janela, pid, uid: p.uid, guid: p.guid, aviso: 0, versao: 0, dica: String::new(), mostra_dica: false, escondido: false, imagem: None });
                e.mudou = true;
                self.todos.len() - 1
            }
        };
        let v = &mut self.todos[i];
        e.aceito = true;
        // O que tem nome próprio (GUID) às vezes deixa a janela de fora depois de se apresentar.
        if pid != 0 && (v.janela, v.uid) != (p.janela, p.uid) {
            (v.janela, v.pid, v.uid) = (p.janela, pid, p.uid);
        }
        if p.fazer == JUNTAR {
            v.versao = 0;
        }
        if p.marcas & COM_AVISO != 0 {
            v.aviso = p.aviso;
        }
        if p.marcas & COM_ICONE != 0 {
            let nova = imagem.map(Arc::new);
            if v.imagem.as_deref() != nova.as_deref() {
                v.imagem = nova;
                e.mudou = true;
            }
        }
        if p.marcas & COM_DICA != 0 {
            v.mostra_dica = p.marcas & MOSTRA_DICA != 0;
            if v.dica != p.dica {
                v.dica = p.dica.clone();
                e.mudou = true;
            }
        }
        if p.marcas & COM_ESTADO != 0 && p.estado.1 & ESCONDIDO != 0 {
            let some = p.estado.0 & ESCONDIDO != 0;
            e.mudou |= std::mem::replace(&mut v.escondido, some) != some;
        }
        if p.marcas & COM_BALAO != 0 {
            // Um balão sem texto retira o que estiver à vista.
            if p.texto.is_empty() {
                e.calou = Some(v.id);
            } else {
                e.balao = Some(Balao { icone: v.id, titulo: p.titulo.clone(), texto: p.texto.clone(), tipo: p.tipo & 0xf });
            }
        }
        e
    }

    /// Os que se mostram, na ordem em que chegaram.
    pub fn a_vista(&self) -> Vec<Icone> {
        self.todos.iter().filter(|i| !i.escondido && i.imagem.is_some() && !do_windows(i.guid)).cloned().collect()
    }

    /// Tira os que o dono deixou para trás. Devolve se havia algum.
    pub fn limpar(&mut self, vive: impl Fn(&Icone) -> bool) -> bool {
        let n = self.todos.len();
        self.todos.retain(vive);
        n != self.todos.len()
    }

    pub fn esvaziar(&mut self) {
        self.todos = Vec::new();
    }
}

/* ---------------- o que o dono ouve ---------------- */

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Botao {
    Esquerdo,
    Direito,
    Meio,
}

/// O que a pessoa fez com o ícone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gesto {
    Chegou,
    Andou,
    Saiu,
    Desceu(Botao),
    /// O segundo clique desceu, a tempo.
    Duplo(Botao),
    Subiu(Botao),
    /// Enter ou espaço.
    Tecla,
    /// A tecla do menu.
    TeclaDoMenu,
    BalaoAbriu,
    BalaoAcabou,
    BalaoClicado,
}

const SELECIONOU: u32 = 0x400;
const SELECIONOU_NA_TECLA: u32 = 0x401;
const MENU: u32 = 0x7b;

/// As mensagens de cada gesto, pela versão que o dono pediu.
pub fn mensagens(g: Gesto, versao: u32, dica_do_dono: bool) -> Vec<u32> {
    let nova = versao >= 3;
    let com = |m: u32, mais: u32| if nova { vec![m, mais] } else { vec![m] };
    match g {
        Gesto::Chegou if dica_do_dono => vec![0x200, 0x406],
        Gesto::Chegou | Gesto::Andou => vec![0x200],
        Gesto::Saiu if dica_do_dono => vec![0x407],
        Gesto::Saiu => vec![],
        Gesto::Desceu(b) => vec![match b { Botao::Esquerdo => 0x201, Botao::Direito => 0x204, Botao::Meio => 0x207 }],
        Gesto::Duplo(b) => vec![match b { Botao::Esquerdo => 0x203, Botao::Direito => 0x206, Botao::Meio => 0x209 }],
        Gesto::Subiu(Botao::Esquerdo) => com(0x202, SELECIONOU),
        Gesto::Subiu(Botao::Direito) => com(0x205, MENU),
        Gesto::Subiu(Botao::Meio) => vec![0x208],
        Gesto::Tecla if nova => vec![SELECIONOU_NA_TECLA],
        Gesto::Tecla => vec![0x201, 0x202],
        Gesto::TeclaDoMenu if nova => vec![MENU],
        Gesto::TeclaDoMenu => vec![0x204, 0x205],
        Gesto::BalaoAbriu => vec![0x402],
        Gesto::BalaoAcabou => vec![0x404],
        Gesto::BalaoClicado => vec![0x405],
    }
}

/// Os dois números da mensagem: até a versão 3, quem e o quê; na 4, onde e (o quê, quem).
pub fn embrulhar(m: u32, versao: u32, uid: u32, (x, y): (i32, i32)) -> (usize, isize) {
    let par = |a: u32, b: u32| (a & 0xffff | b << 16) as usize;
    if versao >= 4 {
        (par(x as u32, y as u32), par(m, uid) as u32 as i32 as isize)
    } else {
        (uid as usize, m as isize)
    }
}

/* ---------------- os pontos do ícone ---------------- */

/// Um ícone antigo não tem alfa: quem diz o que é vazado é a máscara. `mascara`: em branco, vazado.
fn acabar(cor: &mut [u8], mascara: &[u8]) {
    if cor.chunks_exact(4).all(|p| p[3] == 0) {
        for (p, m) in cor.chunks_exact_mut(4).zip(mascara.chunks_exact(4)) {
            if m[0] == 0 { p[3] = 255 } else { p.fill(0) }
        }
        return;
    }
    for p in cor.chunks_exact_mut(4) {
        let a = p[3] as u32;
        p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * a + 127) / 255) as u8);
    }
}

/// Lê o ícone. A alça veio de outro programa: a que não vale o Windows recusa, e a grande demais fica de fora.
pub unsafe fn ler_icone(alca: usize) -> Option<Imagem> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};
    if alca == 0 {
        return None;
    }
    let mut i = ICONINFO::default();
    GetIconInfo(HICON(alca as *mut _), &mut i).ok()?;
    let ler = |b: HBITMAP| -> Option<(i32, i32, Vec<u8>)> {
        let mut m = BITMAP::default();
        if b.is_invalid() || GetObjectW(b, std::mem::size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        if !(1..=256).contains(&w) || !(1..=512).contains(&h) {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut c = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = GetDC(HWND::default());
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut c, DIB_RGB_COLORS);
        ReleaseDC(HWND::default(), dc);
        (n == h).then_some((w, h, px))
    };
    let (cor, mascara) = (ler(i.hbmColor), ler(i.hbmMask));
    for b in [i.hbmColor, i.hbmMask] {
        if !b.is_invalid() {
            let _ = DeleteObject(b);
        }
    }
    let (w, h, mut px, mascara) = match (cor, mascara) {
        (Some((w, h, cor)), Some((mw, mh, m))) if (w, h) == (mw, mh) => (w, h, cor, m),
        (Some((w, h, cor)), _) => { let m = vec![0; cor.len()]; (w, h, cor, m) }
        // Preto e branco: as duas metades numa imagem só, a máscara em cima e o desenho embaixo.
        (None, Some((w, h, mut m))) if h % 2 == 0 => {
            let mut cor = m.split_off(m.len() / 2);
            cor.chunks_exact_mut(4).for_each(|p| p[3] = 0);
            (w, h / 2, cor, m)
        }
        _ => return None,
    };
    acabar(&mut px, &mascara);
    Some(Imagem { w: w as u32, h: h as u32, bgra: px })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Um pedido como o Windows o manda.
    pub(crate) fn cru(fazer: u32, janela: u32, uid: u32, marcas: u32, f: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut b = vec![0u8; 1484];
        for (o, v) in [(0, ASSINATURA), (4, fazer), (8, 956), (12, janela), (16, uid), (20, marcas), (24, 0x8001), (28, 0x1002d)] {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        f(&mut b);
        b
    }
    fn escrever(b: &mut [u8], o: usize, s: &str) {
        s.encode_utf16().enumerate().for_each(|(i, c)| b[o + i * 2..o + i * 2 + 2].copy_from_slice(&c.to_le_bytes()));
    }
    fn img(c: u8) -> Option<Imagem> {
        Some(Imagem { w: 1, h: 1, bgra: vec![c; 4] })
    }

    #[test]
    fn nada_e_lido_fora_do_que_chegou() {
        let b = cru(JUNTAR, 7, 1, 0xff, |b| b[em::DICA..em::DICA + 256].fill(0x41));
        for n in 0..b.len() {
            assert_eq!(ler(&b[..n]).is_some(), n >= em::FIM, "{n}");
            let _ = ler_onde(&b[..n]);
        }
        // O texto sem zero no fim para no fim do campo.
        assert_eq!(ler(&b).unwrap().dica.chars().count(), 128);
        assert!(ler(&vec![0; 2000]).is_none(), "sem a assinatura");
        // Lixo com a assinatura certa não derruba nada.
        let mut lista = Lista::default();
        for s in 0..400u32 {
            let mut x = s.wrapping_mul(2654435761) | 1;
            let mut lixo: Vec<u8> = (0..1484).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
            lixo[..4].copy_from_slice(&ASSINATURA.to_le_bytes());
            lixo[4..8].copy_from_slice(&(s % 7).to_le_bytes());
            lista.aplicar(&ler(&lixo).unwrap(), s % 3, img(1));
        }
        assert!(lista.todos.len() <= MAXIMO);
    }

    #[test]
    fn a_alca_estende_o_sinal() {
        assert_eq!(ler(&cru(JUNTAR, 0xffff_0001, 1, 0, |_| ())).unwrap().janela as isize, 0xffff_0001u32 as i32 as isize);
    }

    #[test]
    fn o_icone_nasce_muda_e_sai() {
        let mut l = Lista::default();
        let p = |f, m, t: &str| ler(&cru(f, 7, 1, m, |b| escrever(b, em::DICA, t))).unwrap();
        let e = l.aplicar(&p(JUNTAR, 7, "Um"), 50, img(9));
        assert!(e.aceito && e.novo && e.mudou);
        let v = l.a_vista();
        assert_eq!((v.len(), v[0].dica.as_str(), v[0].aviso, v[0].pid), (1, "Um", 0x8001, 50));
        assert!(!l.aplicar(&p(MUDAR, 6, "Um"), 50, img(9)).mudou, "igual não repinta");
        assert!(l.aplicar(&p(MUDAR, 6, "Dois"), 50, img(9)).mudou);
        assert!(l.aplicar(&p(MUDAR, 2, ""), 50, img(8)).mudou);
        assert_eq!(l.a_vista()[0].dica, "Dois", "sem a marca, o texto não vale");
        // Escondido, e de volta.
        let estado = |v: u32| ler(&cru(MUDAR, 7, 1, COM_ESTADO, |b| { b[em::ESTADO] = v as u8; b[em::ESTADO + 4] = 1; })).unwrap();
        assert!(l.aplicar(&estado(1), 50, None).mudou && l.a_vista().is_empty());
        assert!(l.aplicar(&estado(0), 50, None).mudou && l.a_vista().len() == 1);
        // Outro número na mesma janela é outro ícone; tirar um não leva o outro.
        l.aplicar(&ler(&cru(JUNTAR, 7, 2, 7, |_| ())).unwrap(), 50, img(1));
        assert!(l.aplicar(&p(TIRAR, 0, ""), 50, None).mudou && l.a_vista().len() == 1);
        assert!(!l.aplicar(&p(TIRAR, 0, ""), 50, None).aceito);
        assert!(l.limpar(|_| false) && l.a_vista().is_empty());
    }

    #[test]
    fn quem_ja_estava_aberto_entra_pela_mudanca_e_o_morto_nao() {
        let mut l = Lista::default();
        let p = ler(&cru(MUDAR, 7, 1, 7, |_| ())).unwrap();
        assert!(!l.aplicar(&p, 0, img(1)).aceito);
        assert!(l.aplicar(&p, 50, img(1)).novo && l.a_vista().len() == 1);
    }

    #[test]
    fn o_guid_manda_e_a_janela_pode_faltar() {
        let mut l = Lista::default();
        let p = |f, janela| ler(&cru(f, janela, 1, 7 | COM_GUID, |b| b[em::GUID..em::GUID + 16].fill(3))).unwrap();
        l.aplicar(&p(JUNTAR, 7), 50, img(1));
        assert!(!l.aplicar(&p(MUDAR, 0), 0, img(2)).novo);
        assert_eq!(l.a_vista()[0].janela, 7, "a que se conhece fica");
        l.aplicar(&p(JUNTAR, 9), 60, img(2));
        assert_eq!(l.a_vista().iter().map(|i| (i.janela, i.pid)).collect::<Vec<_>>(), [(9, 60)], "o programa reabriu: é o mesmo ícone");
    }

    #[test]
    fn os_do_windows_nao_aparecem() {
        let mut l = Lista::default();
        let volume = [0x73, 0xAE, 0x20, 0x78, 0xE3, 0x23, 0x29, 0x42, 0x82, 0xC1, 0xE4, 0x1C, 0xB6, 0x7D, 0x5B, 0x9C];
        l.aplicar(&ler(&cru(JUNTAR, 7, 1, 7 | COM_GUID, |b| b[em::GUID..em::GUID + 16].copy_from_slice(&volume))).unwrap(), 50, img(1));
        assert!(l.a_vista().is_empty());
    }

    #[test]
    fn o_balao_chega_e_o_vazio_o_retira() {
        let mut l = Lista::default();
        let p = |t: &str| ler(&cru(JUNTAR, 7, 1, 7 | COM_BALAO, |b| { escrever(b, em::TEXTO, t); escrever(b, em::TITULO, "T"); b[em::TIPO] = 2; })).unwrap();
        let b = l.aplicar(&p("olá"), 50, img(1)).balao.unwrap();
        assert_eq!((b.titulo.as_str(), b.texto.as_str(), b.tipo), ("T", "olá", 2));
        let e = l.aplicar(&p(""), 50, img(1));
        assert!(e.balao.is_none() && e.calou == Some(b.icone));
    }

    #[test]
    fn cada_versao_ouve_do_seu_jeito() {
        use Botao::*;
        let m = |g, v| mensagens(g, v, v >= 4);
        assert_eq!(m(Gesto::Subiu(Esquerdo), 0), [0x202]);
        assert_eq!(m(Gesto::Subiu(Esquerdo), 3), [0x202, 0x400]);
        assert_eq!(m(Gesto::Subiu(Direito), 0), [0x205]);
        assert_eq!(m(Gesto::Subiu(Direito), 4), [0x205, 0x7b]);
        assert_eq!((m(Gesto::Tecla, 0), m(Gesto::Tecla, 4)), (vec![0x201, 0x202], vec![0x401]));
        assert_eq!((m(Gesto::TeclaDoMenu, 0), m(Gesto::TeclaDoMenu, 3)), (vec![0x204, 0x205], vec![0x7b]));
        assert_eq!((m(Gesto::Chegou, 3), m(Gesto::Chegou, 4)), (vec![0x200], vec![0x200, 0x406]));
        assert_eq!(mensagens(Gesto::Chegou, 4, false), [0x200], "ele pediu a dica comum");
        assert_eq!(embrulhar(0x202, 0, 77, (5, 6)), (77, 0x202));
        assert_eq!(embrulhar(0x202, 3, 77, (5, 6)), (77, 0x202));
        assert_eq!(embrulhar(0x202, 4, 77, (5, 6)), (6 << 16 | 5, 77 << 16 | 0x202));
        // Numa tela à esquerda da principal.
        assert_eq!(embrulhar(0x202, 4, 77, (-5, 6)).0, 6 << 16 | 0xfffb);
    }

    #[test]
    fn o_icone_sem_alfa_usa_a_mascara() {
        let mut cor = vec![10, 20, 30, 0, 0, 0, 0, 0];
        acabar(&mut cor, &[255, 255, 255, 0, 0, 0, 0, 0]);
        assert_eq!(cor, [0, 0, 0, 0, 0, 0, 0, 255], "o preto de dentro do desenho fica");
        let mut cor = vec![200, 100, 50, 128, 9, 9, 9, 0];
        acabar(&mut cor, &[0; 8]);
        assert_eq!(cor, [100, 50, 25, 128, 0, 0, 0, 0]);
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_WARNING};
            let i = ler_icone(LoadIconW(None, IDI_WARNING).unwrap().0 as usize).unwrap();
            assert!(i.w >= 16 && i.bgra.len() == (i.w * i.h * 4) as usize && i.bgra.chunks(4).any(|p| p[3] == 255) && i.bgra[3] == 0);
            assert!(ler_icone(0x1234_5678).is_none() && ler_icone(0).is_none());
        }
    }
}
