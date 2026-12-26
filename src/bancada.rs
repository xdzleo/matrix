//! A bancada do laço da tela: ciclos de processador e alocações de cada volta, só da thread dela.
//!
//! Compilada só com `--features bancada`; no app publicado as chamadas não são nada. Ciclos, e
//! não relógio: o que outro programa gasta na máquina não entra na conta. Uso, junto com
//! `--background-test`: `--amostras arquivo.tsv`, uma linha por volta (`desenhou`, ciclos e
//! alocações dos serviços, ciclos e alocações do quadro). `--pilhas arquivo.txt`: quem pediu cada
//! memória nos quadros 100 a 119, um endereço por coluna, contado do começo do executável.

#[cfg(not(feature = "bancada"))]
mod nada {
    #[inline(always)] pub fn volta() {}
    #[inline(always)] pub fn quadro() {}
    #[inline(always)] pub fn fim() {}
    #[inline(always)] pub fn gravar() {}
}
#[cfg(not(feature = "bancada"))]
pub use nada::*;

#[cfg(feature = "bancada")]
mod conta {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::{Cell, RefCell};

    thread_local! {
        static FEITAS: Cell<u64> = const { Cell::new(0) };
        static LACO: RefCell<Laco> = const { RefCell::new(Laco { inicio: None, meio: None, voltas: Vec::new() }) };
    }
    struct Contador;
    #[global_allocator]
    static CONTADOR: Contador = Contador;
    unsafe impl GlobalAlloc for Contador {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 { let _ = FEITAS.try_with(|c| c.set(c.get() + 1)); pilha(); System.alloc(l) }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { let _ = FEITAS.try_with(|c| c.set(c.get() + 1)); pilha(); System.alloc_zeroed(l) }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 { let _ = FEITAS.try_with(|c| c.set(c.get() + 1)); pilha(); System.realloc(p, l, n) }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) { System.dealloc(p, l) }
    }

    const FUNDO: usize = 24;
    thread_local! {
        /// Os quadros desenhados, e as pilhas guardadas (com o espaço todo já pedido).
        static QUADROS: Cell<u32> = const { Cell::new(0) };
        static OLHANDO: Cell<bool> = const { Cell::new(false) };
        static PILHAS: RefCell<Vec<[usize; FUNDO]>> = const { RefCell::new(Vec::new()) };
    }
    fn pilha() {
        if !OLHANDO.try_with(Cell::get).unwrap_or(false) { return; }
        PILHAS.with(|p| if let Ok(mut p) = p.try_borrow_mut() {
            if p.len() < p.capacity() {
                let mut v = [0usize; FUNDO];
                unsafe { RtlCaptureStackBackTrace(2, FUNDO as u32, v.as_mut_ptr(), std::ptr::null_mut()) };
                p.push(v);
            }
        });
    }
    fn pedido(qual: &str) -> Option<String> { std::env::args().skip_while(|a| a != qual).nth(1) }

    type Ponto = (u64, u64);
    struct Laco { inicio: Option<Ponto>, meio: Option<Ponto>, voltas: Vec<[u64; 5]> }
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryThreadCycleTime(thread: isize, ciclos: *mut u64) -> i32;
        fn GetCurrentThread() -> isize;
        fn RtlCaptureStackBackTrace(pular: u32, quantos: u32, saida: *mut usize, soma: *mut u32) -> u16;
        fn GetModuleHandleW(nome: *const u16) -> usize;
    }
    fn agora() -> Ponto {
        let mut c = 0;
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
        (c, FEITAS.with(Cell::get))
    }
    fn fechar(desenhou: bool) {
        let fim = agora();
        LACO.with(|l| {
            let mut l = l.borrow_mut();
            let (inicio, meio) = (l.inicio.take(), l.meio.take());
            if let Some(i) = inicio {
                let m = meio.unwrap_or(fim);
                l.voltas.push([desenhou as u64, m.0 - i.0, m.1 - i.1, fim.0 - m.0, fim.1 - m.1]);
            }
        });
    }
    /// O começo da volta (a anterior, se não desenhou, acaba aqui).
    pub fn volta() { fechar(false); let p = agora(); LACO.with(|l| l.borrow_mut().inicio = Some(p)); }
    /// Os serviços acabaram: daqui em diante é a entrada e a tela.
    pub fn quadro() {
        let n = QUADROS.get() + 1;
        QUADROS.set(n);
        if n == 100 && pedido("--pilhas").is_some() { PILHAS.with(|p| p.borrow_mut().reserve(100_000)); }
        OLHANDO.set((100..120).contains(&n));
        let p = agora();
        LACO.with(|l| l.borrow_mut().meio = Some(p));
    }
    /// O quadro foi entregue à placa.
    pub fn fim() { OLHANDO.set(false); fechar(true); }
    pub fn gravar() {
        if let Some(arquivo) = pedido("--pilhas") {
            let base = unsafe { GetModuleHandleW(std::ptr::null()) };
            let texto: String = PILHAS.with(|p| p.borrow().iter().map(|v| v.iter().map(|e| format!("{:x} ", e.wrapping_sub(base))).collect::<String>() + "\n").collect());
            if let Err(e) = std::fs::write(&arquivo, texto) { eprintln!("bancada: {arquivo}: {e}"); }
        }
        let Some(arquivo) = pedido("--amostras") else { return };
        let texto: String = LACO.with(|l| l.borrow().voltas.iter().map(|v| format!("{}\t{}\t{}\t{}\t{}\n", v[0], v[1], v[2], v[3], v[4])).collect());
        if let Err(e) = std::fs::write(&arquivo, texto) { eprintln!("bancada: {arquivo}: {e}"); }
    }
}
#[cfg(feature = "bancada")]
pub use conta::*;
