//! A ABERTURA MAIS CURTA: as duas perguntas que quase todo jogo faz antes do primeiro quadro, respondidas na hora.
//!
//! 1. O nome de cada aparelho USB (`HidD_GetProductString`), da lista de `src/aparelhos.rs`.
//! 2. "Todos os aparelhos do PC" pelo WMI: é a receita da Microsoft para separar o controle de Xbox dos outros, copiada
//!    por anos, e leva 60 a 130 ms. Ela só olha o `DeviceID` de cada um, e essa lista o Windows dá em 1 ms por outra porta.
//!
//! NA DÚVIDA, O WINDOWS RESPONDE: aparelho fora da lista, outra classe, outra propriedade ou outro método vão ao de verdade.
use crate::{aparelhos, diz};
use std::{collections::HashMap, ffi::c_void, ptr::{null, null_mut}, sync::{atomic::{AtomicPtr, AtomicU32, Ordering::*}, Arc, Mutex, OnceLock}, time::{Duration, Instant}};
use windows_sys::{core::{BSTR, GUID, HRESULT}, Win32::{Devices::DeviceAndDriverInstallation::*, Foundation::*, System::{Memory::*, Variant::*}}};

type P = *mut c_void;
pub static PRODUTO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
pub static FABRICANTE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
pub static CRIAR_OBJETO: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

unsafe fn nome_pronto(h: HANDLE, onde: P, tam: u32, qual: usize) -> bool {
    // Vazia, ela pode estar sendo escrita agora (o primeiro jogo depois de ligar o PC): olha-se de novo daqui a pouco.
    static LISTA: Mutex<(Option<Instant>, Option<Arc<HashMap<String, aparelhos::Nomes>>>)> = Mutex::new((None, None));
    if onde.is_null() { return false; }
    let l = {
        let Ok(mut g) = LISTA.lock() else { return false };
        if g.1.is_none() && g.0.is_none_or(|t| t.elapsed() > Duration::from_millis(50)) { *g = (Some(Instant::now()), Some(aparelhos::ler()).filter(|m| !m.is_empty()).map(Arc::new)); }
        let Some(l) = g.1.clone() else { return false };
        l
    };
    let Some(n) = aparelhos::chave(h).and_then(|k| l.get(&k)?[qual].as_ref()) else { return false };
    let mut v: Vec<u16> = n.encode_utf16().collect();
    v.push(0);
    if v.len() * 2 > tam as usize { return false; }
    std::ptr::copy_nonoverlapping(v.as_ptr(), onde.cast(), v.len());
    true
}
pub unsafe extern "system" fn produto(h: HANDLE, onde: P, tam: u32) -> u8 {
    if nome_pronto(h, onde, tam, 0) { return 1; }
    std::mem::transmute::<P, unsafe extern "system" fn(HANDLE, P, u32) -> u8>(PRODUTO.load(Relaxed))(h, onde, tam)
}
pub unsafe extern "system" fn fabricante(h: HANDLE, onde: P, tam: u32) -> u8 {
    if nome_pronto(h, onde, tam, 1) { return 1; }
    std::mem::transmute::<P, unsafe extern "system" fn(HANDLE, P, u32) -> u8>(FABRICANTE.load(Relaxed))(h, onde, tam)
}

/* ---------------- a lista de aparelhos pelo WMI ---------------- */

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> GUID { GUID { data1: a, data2: b, data3: c, data4: d } }
const LOCALIZADOR: GUID = guid(0x4590F811, 0x1D3A, 0x11D0, [0x89, 0x1F, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24]);
const IUNKNOWN: GUID = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const SEGURANCA: GUID = guid(0x13D, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const ENUMERADOR: GUID = guid(0x027947E1, 0xD731, 0x11CE, [0xA3, 0x57, 0, 0, 0, 0, 0, 1]);
const OBJETO: GUID = guid(0xDC12A681, 0x737F, 0x11CF, [0x88, 0x4D, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24]);
fn igual(a: &GUID, b: &GUID) -> bool { (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4) }
/// O método `i` do objeto `o`.
unsafe fn metodo(o: P, i: usize) -> P { *(*(o as *const *const P)).add(i) }
unsafe fn segura(o: P) { std::mem::transmute::<P, unsafe extern "system" fn(P) -> u32>(metodo(o, 1))(o); }
unsafe fn solta(o: P) { std::mem::transmute::<P, unsafe extern "system" fn(P) -> u32>(metodo(o, 2))(o); }

/// As tabelas em que se mexeu: a vaga e o método de verdade dela. Cada DLL tem a sua, e uma não serve para a outra.
static TROCADAS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
unsafe fn vaga_de(o: P, i: usize) -> *mut P { (*(o as *const *mut P)).add(i) }
/// O método `i` de verdade de `o`.
unsafe fn antigo(o: P, i: usize) -> P { let v = vaga_de(o, i) as usize; TROCADAS.lock().ok().and_then(|t| t.iter().find(|t| t.0 == v).map(|t| t.1)).unwrap_or(0) as P }
unsafe fn trocar(o: P, i: usize, meu: P) {
    let Ok(mut t) = TROCADAS.lock() else { return };
    let vaga = vaga_de(o, i);
    if *vaga == meu { return; }
    // Outro programa pôs o dele por cima do nosso: trocar de novo faria um chamar o outro sem fim.
    match t.iter().find(|t| t.0 == vaga as usize) { Some(v) if v.1 != *vaga as usize => return, Some(_) => {} None => t.push((vaga as usize, *vaga as usize)) }
    let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
    if VirtualQuery(vaga.cast(), &mut m, std::mem::size_of_val(&m)) == 0 { return; }
    let (roda, mut era) = (m.Protect & 0xF0 != 0, 0);
    if VirtualProtect(vaga.cast(), 8, if roda { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE }, &mut era) == 0 { return; }
    (*(vaga as *const AtomicPtr<c_void>)).store(meu, SeqCst);
    VirtualProtect(vaga.cast(), 8, era, &mut era);
}

pub unsafe extern "system" fn criar_objeto(classe: *const GUID, fora: P, onde: u32, qual: *const GUID, sai: *mut P) -> HRESULT {
    let r = std::mem::transmute::<P, unsafe extern "system" fn(*const GUID, P, u32, *const GUID, *mut P) -> HRESULT>(CRIAR_OBJETO.load(Relaxed))(classe, fora, onde, qual, sai);
    if r >= 0 && classe.as_ref().is_some_and(|c| igual(c, &LOCALIZADOR)) && !sai.is_null() && !(*sai).is_null() { trocar(*sai, 3, ligar as P); }
    r
}
type Ligar = unsafe extern "system" fn(P, BSTR, BSTR, BSTR, BSTR, i32, BSTR, P, *mut P) -> HRESULT;
unsafe extern "system" fn ligar(eu: P, a: BSTR, b: BSTR, c: BSTR, d: BSTR, e: i32, f: BSTR, g: P, sai: *mut P) -> HRESULT {
    let real = antigo(eu, 3);
    if real.is_null() { return E_FAIL; }
    #[cfg(feature = "conta")]
    let t = crate::conta::agora();
    let r = std::mem::transmute::<P, Ligar>(real)(eu, a, b, c, d, e, f, g, sai);
    #[cfg(feature = "conta")]
    crate::conta::LIGAR[0].fetch_add(crate::conta::agora() - t, Relaxed);
    if r >= 0 && !sai.is_null() && !(*sai).is_null() { trocar(*sai, 18, enumerar as P); }
    r
}
unsafe fn texto(s: *const u16) -> String { if s.is_null() { return String::new(); } let n = (0..512).take_while(|i| *s.add(*i) != 0).count(); String::from_utf16_lossy(std::slice::from_raw_parts(s, n)) }
type Enumerar = unsafe extern "system" fn(P, BSTR, i32, P, *mut P) -> HRESULT;
unsafe extern "system" fn enumerar(eu: P, classe: BSTR, jeito: i32, contexto: P, sai: *mut P) -> HRESULT {
    // Sem as propriedades extras (o que o jogo pediu a mais, o Windows responde).
    if contexto.is_null() && !sai.is_null() && jeito & !0x30 == 0 && texto(classe).eq_ignore_ascii_case("Win32_PNPEntity") {
        let ids = presentes();
        if !ids.is_empty() {
            diz!("lista de {} aparelhos, pronta", ids.len());
            segura(eu);
            *sai = Box::into_raw(Box::new(Lista { tabela: &TAB_LISTA, usos: AtomicU32::new(1), svc: eu, reais: Arc::new(Reais(OnceLock::new())), ids: Arc::new(ids), em: Mutex::new(0) })).cast();
            return 0;
        }
    }
    let f = antigo(eu, 18);
    if f.is_null() { return E_FAIL; }
    std::mem::transmute::<P, Enumerar>(f)(eu, classe, jeito, contexto, sai)
}
/// Os aparelhos ligados agora, como o WMI os chama.
pub fn presentes() -> Vec<Vec<u16>> {
    unsafe {
        let s = SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES);
        if s == -1 { return Vec::new(); }
        let (mut d, mut v, mut i): (SP_DEVINFO_DATA, _, _) = (std::mem::zeroed(), Vec::new(), 0);
        d.cbSize = std::mem::size_of_val(&d) as u32;
        while SetupDiEnumDeviceInfo(s, i, &mut d) != 0 {
            i += 1;
            let (mut b, mut n) = ([0u16; 256], 0);
            if SetupDiGetDeviceInstanceIdW(s, &d, b.as_mut_ptr(), 256, &mut n) != 0 { v.push(b[..(n as usize).saturating_sub(1)].iter().map(|c| if (97..123).contains(c) { c - 32 } else { *c }).collect()); }
        }
        SetupDiDestroyDeviceInfoList(s);
        v
    }
}

#[repr(C)]
struct Lista { tabela: &'static [Func; 8], usos: AtomicU32, svc: P, reais: Arc<Reais>, ids: Arc<Vec<Vec<u16>>>, em: Mutex<usize> }
#[repr(C)]
struct Aparelho { tabela: &'static [Func; 27], usos: AtomicU32, svc: P, reais: Arc<Reais>, id: Vec<u16>, real: OnceLock<usize> }
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Func(*const ());
unsafe impl Sync for Func {}

/* `CoSetProxyBlanket` no que veio do WMI: aqui não há chamada a outro processo, e não há o que ajustar. */
static TAB_SEG: [Func; 6] = [Func(seg_qi as _), Func(seg_conta as _), Func(seg_conta as _), Func(seg_como as _), Func(seg_ok as _), Func(seg_copia as _)];
struct Seg(#[allow(dead_code)] &'static [Func; 6]);
static SEG: Seg = Seg(&TAB_SEG);
unsafe extern "system" fn seg_qi(eu: P, q: *const GUID, sai: *mut P) -> HRESULT { if igual(&*q, &SEGURANCA) || igual(&*q, &IUNKNOWN) { *sai = eu; 0 } else { *sai = null_mut(); E_NOINTERFACE } }
unsafe extern "system" fn seg_conta(_: P) -> u32 { 1 }
unsafe extern "system" fn seg_como(_: P, _: P, autentica: *mut u32, autoriza: *mut u32, nome: *mut P, nivel: *mut u32, imita: *mut u32, quem: *mut P, extra: *mut u32) -> HRESULT {
    // O que a receita da Microsoft pede, e o que o de verdade diria.
    for (p, v) in [(autentica, 10), (autoriza, 0), (nivel, 3), (imita, 3), (extra, 0)] { if !p.is_null() { *p = v; } }
    for p in [nome, quem] { if !p.is_null() { *p = null_mut(); } }
    0
}
unsafe extern "system" fn seg_copia(_: P, o: P, sai: *mut P) -> HRESULT { if o.is_null() || sai.is_null() { return E_POINTER; } segura(o); *sai = o; 0 }
unsafe extern "system" fn seg_ok(_: P) -> HRESULT { 0 }
unsafe fn qual(eu: P, q: *const GUID, meu: &GUID, sai: *mut P) -> HRESULT {
    if igual(&*q, &SEGURANCA) { *sai = &raw const SEG as P; return 0; }
    if igual(&*q, &IUNKNOWN) || igual(&*q, meu) { *sai = eu; segura(eu); return 0; }
    *sai = null_mut();
    E_NOINTERFACE
}

static TAB_LISTA: [Func; 8] = [Func(l_qi as _), Func(l_mais as _), Func(l_menos as _), Func(l_volta as _), Func(l_proximos as _), Func(l_nao as _), Func(l_copia as _), Func(l_pula as _)];
unsafe extern "system" fn l_qi(eu: P, q: *const GUID, sai: *mut P) -> HRESULT { qual(eu, q, &ENUMERADOR, sai) }
unsafe extern "system" fn l_mais(eu: P) -> u32 { (*(eu as *const Lista)).usos.fetch_add(1, AcqRel) + 1 }
unsafe extern "system" fn l_menos(eu: P) -> u32 {
    let n = (*(eu as *const Lista)).usos.fetch_sub(1, AcqRel) - 1;
    if n == 0 { solta((*(eu as *const Lista)).svc); drop(Box::from_raw(eu as *mut Lista)); }
    n
}
unsafe extern "system" fn l_volta(eu: P) -> HRESULT { *(*(eu as *const Lista)).em.lock().unwrap() = 0; 0 }
/// "Não dá": é o que o WMI diz das listas que só andam para a frente.
unsafe extern "system" fn l_nao(_: P) -> HRESULT { 0x8004_100Cu32 as i32 }
unsafe extern "system" fn l_copia(eu: P, sai: *mut P) -> HRESULT {
    let l = &*(eu as *const Lista);
    let em = *l.em.lock().unwrap();
    segura(l.svc);
    *sai = Box::into_raw(Box::new(Lista { tabela: &TAB_LISTA, usos: AtomicU32::new(1), svc: l.svc, reais: l.reais.clone(), ids: l.ids.clone(), em: Mutex::new(em) })).cast();
    0
}
unsafe extern "system" fn l_pula(eu: P, _: i32, n: u32) -> HRESULT {
    let l = &*(eu as *const Lista);
    let mut em = l.em.lock().unwrap();
    *em += n as usize;
    i32::from(*em > l.ids.len())
}
unsafe extern "system" fn l_proximos(eu: P, _: i32, n: u32, sai: *mut P, deu: *mut u32) -> HRESULT {
    let l = &*(eu as *const Lista);
    let mut em = l.em.lock().unwrap();
    let mut k = 0;
    while k < n && *em < l.ids.len() {
        segura(l.svc);
        *sai.add(k as usize) = Box::into_raw(Box::new(Aparelho { tabela: &TAB_APARELHO, usos: AtomicU32::new(1), svc: l.svc, reais: l.reais.clone(), id: l.ids[*em].clone(), real: OnceLock::new() })).cast();
        *em += 1;
        k += 1;
    }
    if !deu.is_null() { *deu = k; }
    i32::from(k < n)
}

static TAB_APARELHO: [Func; 27] = [
    Func(a_qi as _), Func(a_mais as _), Func(a_menos as _), Func(outro::<3> as _), Func(a_get as _), Func(outro::<5> as _), Func(outro::<6> as _), Func(outro::<7> as _), Func(outro::<8> as _),
    Func(outro::<9> as _), Func(outro::<10> as _), Func(outro::<11> as _), Func(outro::<12> as _), Func(outro::<13> as _), Func(outro::<14> as _), Func(outro::<15> as _), Func(a_compara as _), Func(outro::<17> as _),
    Func(outro::<18> as _), Func(outro::<19> as _), Func(outro::<20> as _), Func(outro::<21> as _), Func(outro::<22> as _), Func(outro::<23> as _), Func(outro::<24> as _), Func(outro::<25> as _), Func(outro::<26> as _)];
/// OS DE VERDADE, TODOS DE UMA VEZ, no primeiro pedido que não for o `DeviceID`: um jogo que leia o nome de cada um faria
/// 250 perguntas ao WMI no lugar de uma, e abriria mais devagar do que sem nós.
struct Reais(OnceLock<HashMap<Vec<u16>, usize>>);
impl Drop for Reais { fn drop(&mut self) { for o in self.0.get().into_iter().flat_map(|m| m.values()) { unsafe { solta(*o as P); } } } }
unsafe fn buscar(svc: P) -> HashMap<Vec<u16>, usize> {
    let mut m = HashMap::new();
    let f = antigo(svc, 18);
    if f.is_null() { return m; }
    let c: Vec<u16> = "Win32_PNPEntity".encode_utf16().collect();
    let (b, mut e) = (SysAllocStringLen(c.as_ptr(), c.len() as u32), null_mut());
    let r = std::mem::transmute::<P, Enumerar>(f)(svc, b, 0, null_mut(), &mut e);
    SysFreeString(b);
    diz!("o jogo quis mais dos aparelhos: {r:#x}");
    if r < 0 || e.is_null() { return m; }
    let nome: Vec<u16> = "DeviceID\0".encode_utf16().collect();
    loop {
        let (mut o, mut n) = ([null_mut(); 32], 0u32);
        let r = std::mem::transmute::<P, unsafe extern "system" fn(P, i32, u32, *mut P, *mut u32) -> HRESULT>(metodo(e, 4))(e, 10_000, 32, o.as_mut_ptr(), &mut n);
        for o in &o[..n as usize] {
            let mut v: VARIANT = std::mem::zeroed();
            let k = std::mem::transmute::<P, unsafe extern "system" fn(P, *const u16, i32, *mut VARIANT, P, P) -> HRESULT>(metodo(*o, 4))(*o, nome.as_ptr(), 0, &mut v, null_mut(), null_mut());
            let id = if k >= 0 && v.Anonymous.Anonymous.vt == VT_BSTR { texto(v.Anonymous.Anonymous.Anonymous.bstrVal).to_uppercase().encode_utf16().collect() } else { Vec::new() };
            VariantClear(&mut v);
            if let Some(velho) = m.insert(id, *o as usize) { solta(velho as P); }
        }
        if r != 0 || n == 0 { break; }
    }
    solta(e);
    m
}
unsafe fn de_verdade(a: &Aparelho) -> P {
    *a.real.get_or_init(|| {
        if let Some(o) = a.reais.0.get_or_init(|| buscar(a.svc)).get(&a.id) { segura(*o as P); return *o; }
        let mut c: Vec<u16> = "Win32_PNPEntity.DeviceID=\"".encode_utf16().collect();
        for x in &a.id { if *x == 92 || *x == 34 { c.push(92); } c.push(*x); }
        c.push(34);
        let (b, mut o) = (SysAllocStringLen(c.as_ptr(), c.len() as u32), null_mut());
        let r = std::mem::transmute::<P, unsafe extern "system" fn(P, BSTR, i32, P, *mut P, P) -> HRESULT>(metodo(a.svc, 6))(a.svc, b, 0, null_mut(), &mut o, null_mut());
        SysFreeString(b);
        if r >= 0 { o as usize } else { 0 }
    }) as P
}
#[link(name = "oleaut32")]
extern "system" { fn SysAllocStringLen(s: *const u16, n: u32) -> BSTR; fn SysFreeString(s: BSTR); fn VariantClear(v: *mut VARIANT) -> HRESULT; }
/// Os outros métodos, pelo de verdade. Nenhum tem mais de sete argumentos: os que sobram ele nem olha.
unsafe extern "system" fn outro<const I: usize>(eu: P, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize) -> HRESULT {
    let o = de_verdade(&*(eu as *const Aparelho));
    if o.is_null() { return 0x8004_1002u32 as i32; }
    std::mem::transmute::<P, unsafe extern "system" fn(P, usize, usize, usize, usize, usize, usize, usize) -> HRESULT>(metodo(o, I))(o, a, b, c, d, e, f, g)
}
unsafe extern "system" fn a_qi(eu: P, q: *const GUID, sai: *mut P) -> HRESULT {
    let r = qual(eu, q, &OBJETO, sai);
    if r >= 0 { return r; }
    let o = de_verdade(&*(eu as *const Aparelho));
    if o.is_null() { return r; }
    std::mem::transmute::<P, unsafe extern "system" fn(P, *const GUID, *mut P) -> HRESULT>(metodo(o, 0))(o, q, sai)
}
/// Comparado com outro dos nossos, o de verdade não saberia o que ele é.
unsafe extern "system" fn a_compara(eu: P, jeito: i32, com: P) -> HRESULT {
    let com = if !com.is_null() && *(com as *const usize) == TAB_APARELHO.as_ptr() as usize { de_verdade(&*(com as *const Aparelho)) } else { com };
    outro::<16>(eu, jeito as usize, com as usize, 0, 0, 0, 0, 0)
}
unsafe extern "system" fn a_mais(eu: P) -> u32 { (*(eu as *const Aparelho)).usos.fetch_add(1, AcqRel) + 1 }
unsafe extern "system" fn a_menos(eu: P) -> u32 {
    let n = (*(eu as *const Aparelho)).usos.fetch_sub(1, AcqRel) - 1;
    if n == 0 {
        let a = Box::from_raw(eu as *mut Aparelho);
        if let Some(o) = a.real.get().filter(|o| **o != 0) { solta(*o as P); }
        solta(a.svc);
    }
    n
}
unsafe extern "system" fn a_get(eu: P, nome: *const u16, jeito: i32, v: *mut VARIANT, tipo: *mut i32, origem: *mut i32) -> HRESULT {
    let a = &*(eu as *const Aparelho);
    let n = texto(nome);
    if !v.is_null() && origem.is_null() && (n.eq_ignore_ascii_case("DeviceID") || n.eq_ignore_ascii_case("PNPDeviceID")) {
        *v = std::mem::zeroed();
        (*v).Anonymous.Anonymous.vt = VT_BSTR;
        (*v).Anonymous.Anonymous.Anonymous.bstrVal = SysAllocStringLen(a.id.as_ptr(), a.id.len() as u32);
        if !tipo.is_null() { *tipo = 8; }
        return 0;
    }
    outro::<4>(eu, nome as usize, jeito as usize, v as usize, tipo as usize, origem as usize, 0, 0)
}
