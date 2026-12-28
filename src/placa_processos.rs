//! A PLACA DE VÍDEO POR PROCESSO: quanto do tempo cada um ocupou os motores dela e quanta memória tem lá. Vem
//! direto do núcleo gráfico do Windows (`D3DKMTQueryStatistics`), como no Gerenciador de Tarefas.
use super::processos_nt::{abrir, Aberto, Proc, Quem};
use std::collections::HashMap;
use std::time::Instant;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::System::Threading::PROCESS_QUERY_INFORMATION;

struct Placa {
    luid: LUID,
    motores: u32,
    /// Os pedaços de memória que são da placa, e não emprestados da RAM.
    dela: Vec<u32>,
}

/// Um processo que a placa conhece.
struct Cliente {
    h: Aberto,
    /// Por placa: usa esta?
    usa: Vec<bool>,
    /// O tempo de cada motor de cada placa, em 100 ns, e quando foi lido.
    antes: Vec<i64>,
    em: Instant,
    visto: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uso {
    /// Por motor, de 0 a 1. Somam-se os do mesmo motor; o uso é o do mais ocupado.
    pub motores: Vec<f32>,
    pub memoria: u64,
}

impl Uso {
    pub fn do_mais_ocupado(motores: &[f32]) -> f32 {
        motores.iter().fold(0f32, |a, b| a.max(*b)).min(1.)
    }
}

#[derive(Default)]
pub struct Placas {
    placas: Vec<Placa>,
    clientes: HashMap<Quem, Option<Cliente>>,
    volta: u32,
}

unsafe fn perguntar(tipo: D3DKMT_QUERYSTATISTICS_TYPE, luid: LUID, h: HANDLE, qual: u32) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut q: D3DKMT_QUERYSTATISTICS = std::mem::zeroed();
    (q.Type, q.AdapterLuid, q.hProcess) = (tipo, luid, h);
    q.Anonymous.QueryNode.NodeId = qual;
    D3DKMTQueryStatistics(&q).is_ok().then_some(q.QueryResult)
}

unsafe fn dizer<T: Default>(h: u32, o_que: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
    let mut e = T::default();
    let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: h, Type: o_que, pPrivateDriverData: &mut e as *mut _ as *mut _, PrivateDriverDataSize: std::mem::size_of::<T>() as u32 };
    D3DKMTQueryAdapterInfo(&mut q).is_ok().then_some(e)
}

/// Quem é a placa: se está mesmo encaixada no PC, e a identificação dela (fabricante, modelo, montadora, revisão).
type Identidade = (bool, [u32; 7]);

/// UM MONITOR VIRTUAL APARECE COMO OUTRA PLACA, igual à de verdade que o desenha e com a conta inteira dela
/// repetida: somadas, um programa parecia usar o dobro da memória. Ela não tem encaixe. Duas placas iguais têm um
/// encaixe cada, e contam as duas.
fn e_repetida(esta: &Identidade, todas: &[Identidade]) -> bool {
    !esta.0 && todas.iter().any(|o| o.0 && o.1 == esta.1)
}

unsafe fn achar_placas() -> Vec<Placa> {
    let mut lista = [D3DKMT_ADAPTERINFO::default(); 16];
    let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: lista.len() as u32, pAdapters: lista.as_mut_ptr() };
    if D3DKMTEnumAdapters2(&mut e).is_err() {
        return Vec::new();
    }
    let lista = &lista[..(e.NumAdapters as usize).min(lista.len())];
    let quem = |a: &D3DKMT_ADAPTERINFO| {
        let encaixe: Option<[u32; 3]> = dizer(a.hAdapter, KMTQAITYPE_ADAPTERADDRESS);
        (encaixe.is_some_and(|e| e[0] != u32::MAX), dizer(a.hAdapter, KMTQAITYPE_PHYSICALADAPTERDEVICEIDS).unwrap_or_default())
    };
    let todas: Vec<Identidade> = lista.iter().map(quem).collect();
    let mut v = Vec::new();
    for (a, q) in lista.iter().zip(&todas) {
        if let Some(r) = perguntar(D3DKMT_QUERYSTATISTICS_ADAPTER, a.AdapterLuid, HANDLE::default(), 0).filter(|_| !e_repetida(q, &todas)) {
            let i = r.AdapterInformation;
            let da_placa = |s: &u32| perguntar(D3DKMT_QUERYSTATISTICS_SEGMENT, a.AdapterLuid, HANDLE::default(), *s).is_some_and(|r| r.SegmentInformation.Aperture == 0);
            v.push(Placa { luid: a.AdapterLuid, motores: i.NodeCount, dela: (0..i.NbSegments).filter(da_placa).collect() });
        }
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
    }
    v
}

impl Placas {
    /// O uso de cada processo desde a leitura anterior; quem não usa a placa não vem.
    pub fn ler(&mut self, procs: &[Proc]) -> HashMap<Quem, Uso> {
        unsafe {
            // Uma placa que entrou ou saiu só é vista de novo quando a tela abre outra vez.
            if self.volta == 0 {
                self.placas = achar_placas();
            }
            self.volta = self.volta.wrapping_add(1).max(1);
            let placas = &self.placas;
            let mut r = HashMap::new();
            for p in procs {
                let c = self.clientes.entry(p.quem).or_insert_with(|| {
                    let h = abrir(p.quem, PROCESS_QUERY_INFORMATION)?;
                    Some(Cliente { h, usa: Vec::new(), antes: Vec::new(), em: Instant::now(), visto: 0 })
                });
                let Some(c) = c else { continue };
                // Quem não usa a placa quase nunca começa a usar: basta olhar de vez em quando, e não todos na mesma volta.
                let novo = c.visto == 0;
                c.visto = self.volta;
                if novo || self.volta % 8 == p.quem.pid / 4 % 8 {
                    c.usa = placas.iter().map(|a| perguntar(D3DKMT_QUERYSTATISTICS_PROCESS_ADAPTER, a.luid, c.h.0, 0).is_some_and(|r| r.ProcessAdapterInformation.NodeCount > 0)).collect();
                }
                if !c.usa.contains(&true) {
                    continue;
                }
                let agora = Instant::now();
                let passou = (agora - c.em).as_secs_f64() * 1e7;
                let mut tempos = Vec::with_capacity(c.antes.len());
                let mut u = Uso::default();
                for (a, usa) in placas.iter().zip(&c.usa) {
                    for m in 0..a.motores {
                        let t = usa.then(|| perguntar(D3DKMT_QUERYSTATISTICS_PROCESS_NODE, a.luid, c.h.0, m)).flatten();
                        tempos.push(t.map_or(0, |r| r.ProcessNodeInformation.RunningTime));
                    }
                    if *usa {
                        u.memoria += a.dela.iter().filter_map(|s| perguntar(D3DKMT_QUERYSTATISTICS_PROCESS_SEGMENT, a.luid, c.h.0, *s)).map(|r| r.ProcessSegmentInformation.BytesCommitted).sum::<u64>();
                    }
                }
                u.motores = tempos.iter().enumerate().map(|(i, t)| c.antes.get(i).filter(|a| **a > 0 && passou > 1e6).map_or(0., |a| ((t - a).max(0) as f64 / passou) as f32)).collect();
                (c.antes, c.em) = (tempos, agora);
                r.insert(p.quem, u);
            }
            let volta = self.volta;
            let vivos: std::collections::HashSet<Quem> = procs.iter().map(|p| p.quem).collect();
            self.clientes.retain(|q, c| c.as_ref().map_or(vivos.contains(q), |c| c.visto == volta));
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_a_placa_de_mentira_sai_da_conta() {
        let ids = |m| [0, 0x10de, m, 0, 0, 0, 1];
        let todas = [(false, ids(5090)), (true, ids(610)), (true, ids(5090)), (false, ids(7)), (true, ids(5090))];
        let ficam: Vec<usize> = (0..todas.len()).filter(|i| !e_repetida(&todas[*i], &todas)).collect();
        assert_eq!(ficam, [1, 2, 3, 4]);
    }
}
