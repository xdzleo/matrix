//! A energia, direto nas chamadas do Windows: o que este PC sabe fazer, as regras (inatividade,
//! tampa, botões, despertadores), dormir, hibernar, desligar e acordar na hora marcada.
//!
//! As regras são do plano de energia em uso e valem para o PC inteiro. Antes da primeira mudança de
//! cada uma, o valor que estava lá é guardado; `restaurar` devolve todos.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use windows::core::{Error, Result, GUID, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::*;

/// O que este PC tem.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sabe {
    /// O repouso comum (S1 a S3).
    pub dormir: bool,
    /// O repouso moderno (S0): no lugar do comum, nos PCs que nascem com ele.
    pub moderno: bool,
    /// O PC consegue hibernar.
    pub hibernar: bool,
    /// A hibernação está ligada: o arquivo dela existe.
    pub hibernacao_ligada: bool,
    /// Os dois juntos: dorme com uma cópia no disco.
    pub hibrido: bool,
    pub tampa: bool,
    pub bateria: bool,
    pub botao_ligar: bool,
    pub botao_dormir: bool,
    /// Um despertador consegue tirar o PC do sono.
    pub despertar: bool,
}

impl Sabe {
    pub fn suspende(&self) -> bool {
        self.dormir || self.moderno
    }
}

pub fn sabe() -> Sabe {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    if !unsafe { GetPwrCapabilities(&mut c) }.as_bool() {
        return Sabe::default();
    }
    entender(&c)
}

fn entender(c: &SYSTEM_POWER_CAPABILITIES) -> Sabe {
    let (moderno, ligada) = (c.AoAc.as_bool(), c.HiberFilePresent.as_bool());
    let dormir = c.SystemS1.as_bool() || c.SystemS2.as_bool() || c.SystemS3.as_bool();
    Sabe {
        dormir,
        moderno,
        hibernar: c.SystemS4.as_bool(),
        hibernacao_ligada: c.SystemS4.as_bool() && ligada,
        hibrido: dormir && !moderno && c.SystemS4.as_bool() && ligada && c.FastSystemS4.as_bool(),
        tampa: c.LidPresent.as_bool(),
        bateria: c.SystemBatteriesPresent.as_bool() && !c.BatteriesAreShortTerm.as_bool(),
        botao_ligar: c.PowerButtonPresent.as_bool(),
        botao_dormir: c.SleepButtonPresent.as_bool(),
        despertar: c.WakeAlarmPresent.as_bool() || c.RtcWake.0 >= PowerSystemSleeping1.0,
    }
}

/// A carga, num PC que tem bateria.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bateria {
    pub cento: u8,
    pub na_tomada: bool,
}

pub fn bateria() -> Option<Bateria> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    a_carga(&s)
}

fn a_carga(s: &SYSTEM_POWER_STATUS) -> Option<Bateria> {
    // 128 é "sem bateria"; 255 é "não sei".
    (s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100).then_some(Bateria { cento: s.BatteryLifePercent, na_tomada: s.ACLineStatus == 1 })
}

// ---- as regras -----------------------------------------------------------------------------------

const SONO: GUID = GUID::from_u128(0x238C9FA8_0AAD_41ED_83F4_97BE242C8F20);
const VIDEO: GUID = GUID::from_u128(0x7516B95F_F776_4464_8C53_06167F40CC99);
const BOTOES: GUID = GUID::from_u128(0x4F971E89_EEBD_4455_A8DE_9E59040E7347);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Regra {
    /// Segundos até a tela apagar; 0 é nunca. As duas seguintes também.
    ApagarTela,
    Dormir,
    Hibernar,
    /// 0 ou 1.
    Hibrido,
    /// Quem pode acordar o PC: 0 ninguém, 1 qualquer despertador, 2 só os importantes.
    Despertadores,
    /// Um `Botao`, nas três.
    BotaoLigar,
    BotaoDormir,
    Tampa,
}

/// O que um botão, ou a tampa, faz. Os números são os do Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Botao {
    Nada = 0,
    Dormir = 1,
    Hibernar = 2,
    Desligar = 3,
    ApagarTela = 4,
}

impl Regra {
    pub const TODAS: [Regra; 8] =
        [Self::ApagarTela, Self::Dormir, Self::Hibernar, Self::Hibrido, Self::Despertadores, Self::BotaoLigar, Self::BotaoDormir, Self::Tampa];

    fn onde(self) -> (GUID, GUID) {
        match self {
            Self::ApagarTela => (VIDEO, GUID::from_u128(0x3C0BC021_C8A8_4E07_A973_6B14CBCB2B7E)),
            Self::Dormir => (SONO, GUID::from_u128(0x29F6C1DB_86DA_48C5_9FDB_F2B67B1F44DA)),
            Self::Hibernar => (SONO, GUID::from_u128(0x9D7815A6_7EE4_497E_8888_515A05F02364)),
            Self::Hibrido => (SONO, GUID::from_u128(0x94AC6D29_73CE_41A6_809F_6363BA21B47E)),
            Self::Despertadores => (SONO, GUID::from_u128(0xBD3B718A_0680_4D9D_8AB2_E1D2B4AC806D)),
            Self::BotaoLigar => (BOTOES, GUID::from_u128(0x7648EFA3_DD9C_4E3E_B566_50F929386280)),
            Self::BotaoDormir => (BOTOES, GUID::from_u128(0x96996BC0_AD50_47EC_923B_6F41874DD9EB)),
            Self::Tampa => (BOTOES, GUID::from_u128(0x5CA83367_6E45_459F_A27B_476B1D01C936)),
        }
    }

    /// Faz sentido neste PC.
    pub fn existe(self, s: &Sabe) -> bool {
        match self {
            Self::ApagarTela | Self::BotaoLigar => true,
            Self::Dormir => s.suspende(),
            Self::Hibernar => s.hibernacao_ligada,
            Self::Hibrido => s.hibrido,
            Self::Despertadores => s.despertar,
            Self::BotaoDormir => s.botao_dormir,
            Self::Tampa => s.tampa,
        }
    }

    fn serve(self, v: u32) -> bool {
        match self {
            // Um sono de poucos segundos deixaria o PC impossível de usar.
            Self::ApagarTela | Self::Dormir | Self::Hibernar => v == 0 || v >= 60,
            Self::Hibrido => v <= 1,
            Self::Despertadores => v <= 2,
            Self::BotaoLigar => v <= 4,
            Self::BotaoDormir | Self::Tampa => v <= 3,
        }
    }
}

/// Na tomada e na bateria.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Valor {
    pub tomada: u32,
    pub bateria: u32,
}

fn certo(e: WIN32_ERROR) -> Result<()> {
    e.ok()
}

fn plano() -> Result<GUID> {
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        certo(PowerGetActiveScheme(HKEY::default(), &mut p))?;
        let g = *p;
        let _ = LocalFree(HLOCAL(p as _));
        Ok(g)
    }
}

pub fn ler(r: Regra) -> Result<Valor> {
    ler_no(&plano()?, r)
}

fn ler_no(plano: &GUID, r: Regra) -> Result<Valor> {
    let ((grupo, regra), mut v) = (r.onde(), Valor::default());
    unsafe {
        certo(PowerReadACValueIndex(HKEY::default(), Some(plano), Some(&grupo), Some(&regra), &mut v.tomada))?;
        certo(WIN32_ERROR(PowerReadDCValueIndex(HKEY::default(), Some(plano), Some(&grupo), Some(&regra), &mut v.bateria)))?;
    }
    Ok(v)
}

fn escrever_no(plano: &GUID, r: Regra, v: Valor) -> Result<()> {
    let (grupo, regra) = r.onde();
    unsafe {
        certo(PowerWriteACValueIndex(HKEY::default(), plano, Some(&grupo), Some(&regra), v.tomada))?;
        certo(WIN32_ERROR(PowerWriteDCValueIndex(HKEY::default(), plano, Some(&grupo), Some(&regra), v.bateria)))
    }
}

/// Como estava antes de o Matrix mexer: plano → regra → valor.
type Originais = BTreeMap<String, BTreeMap<Regra, Valor>>;

fn arquivo() -> PathBuf {
    super::ajustes::pasta().join("energia-originais.json")
}

/// O nome de um plano no arquivo. O `GUID::from` do `windows` cai com um texto torto.
fn guid(s: &str) -> Option<GUID> {
    let certo = s.len() == 36 && s.bytes().enumerate().all(|(i, b)| if [8, 13, 18, 23].contains(&i) { b == b'-' } else { b.is_ascii_hexdigit() });
    certo.then(|| GUID::from(s))
}

/// `None` se o arquivo existe e não se lê: aí não se mexe em nada, para não perder o que valia.
fn originais() -> Option<Originais> {
    match std::fs::read(arquivo()) {
        Ok(b) => serde_json::from_slice(&b).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Originais::new()),
        Err(_) => None,
    }
}

/// Guarda o valor antigo, se ainda não há um guardado. `true` se mudou algo.
fn lembrar(o: &mut Originais, plano: &str, r: Regra, antes: Valor) -> bool {
    let do_plano = o.entry(plano.into()).or_default();
    let novo = !do_plano.contains_key(&r);
    do_plano.entry(r).or_insert(antes);
    novo
}

/// Muda uma regra no plano em uso, depois de guardar a que estava.
pub fn mudar(r: Regra, v: Valor) -> std::result::Result<(), String> {
    if !r.serve(v.tomada) || !r.serve(v.bateria) {
        return Err("Valor que o Windows não aceita".into());
    }
    let p = plano().map_err(|e| e.message())?;
    let antes = ler_no(&p, r).map_err(|e| e.message())?;
    if antes == v {
        return Ok(());
    }
    let mut o = originais().ok_or("Não deu para ler a cópia dos valores de antes; nada foi mudado")?;
    if lembrar(&mut o, &format!("{p:?}"), r, antes) {
        super::ajustes::gravar_json(&arquivo(), &o).map_err(|e| format!("Não deu para guardar o valor de antes: {e}"))?;
    }
    escrever_no(&p, r, v).and_then(|()| certo(unsafe { PowerSetActiveScheme(HKEY::default(), Some(&p)) })).map_err(|e| {
        let _ = escrever_no(&p, r, antes);
        e.message()
    })
}

pub fn mudou_algo() -> bool {
    originais().is_none_or(|o| !o.is_empty())
}

/// Devolve tudo o que o Matrix mudou, em todos os planos.
pub fn restaurar() -> std::result::Result<(), String> {
    let mut falhas = Vec::new();
    let mut o = originais().ok_or("Não deu para ler a cópia dos valores de antes")?;
    o.retain(|p, regras| {
        let Some(g) = guid(p) else { return false };
        regras.retain(|&r, &mut v| match escrever_no(&g, r, v) {
            Ok(()) => false,
            // O plano foi apagado: não há onde devolver.
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => false,
            Err(e) => {
                falhas.push(e.message());
                true
            }
        });
        !regras.is_empty()
    });
    if o.is_empty() { std::fs::remove_file(arquivo()).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) } else { super::ajustes::gravar_json(&arquivo(), &o) }
        .map_err(|e| e.to_string())?;
    if let Ok(p) = plano() {
        let _ = unsafe { PowerSetActiveScheme(HKEY::default(), Some(&p)) };
    }
    falhas.pop().map_or(Ok(()), Err)
}

// ---- a hibernação --------------------------------------------------------------------------------

/// O arquivo da hibernação ocupa 40% da memória do PC, no disco do Windows.
fn precisa(memoria: u64) -> u64 {
    memoria / 10 * 4
}

/// Quanto o arquivo vai ocupar e quanto há livre, em bytes.
pub fn espaco_da_hibernacao() -> Option<(u64, u64)> {
    use windows::Win32::System::SystemInformation::{GetSystemWindowsDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        GlobalMemoryStatusEx(&mut m).ok()?;
        let (mut pasta, mut livre) = ([0u16; 260], 0u64);
        (GetSystemWindowsDirectoryW(Some(&mut pasta)) > 0).then_some(())?;
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(PCWSTR(pasta.as_ptr()), None, None, Some(&mut livre)).ok()?;
        Some((precisa(m.ullTotalPhys), livre))
    }
}

/// Liga ou desliga a hibernação do Windows (pede administrador). Ao ligar, deixa 5 GB de folga.
pub fn hibernacao(ligar: bool) -> std::result::Result<(), String> {
    if ligar {
        let (quer, livre) = espaco_da_hibernacao().ok_or("Não deu para ver o espaço do disco")?;
        if livre < quer + (5 << 30) {
            return Err(format!("O arquivo da hibernação precisa de {} GB e há {} GB livres", quer >> 30, livre >> 30));
        }
    }
    com_privilegio(SE_CREATE_PAGEFILE_NAME, || {
        let v = BOOLEAN::from(ligar);
        unsafe { CallNtPowerInformation(SystemReserveHiberFile, Some(&v as *const _ as _), 1, None, 0) }.ok()
    })
    .map_err(|e| e.message())
}

// ---- dormir, reiniciar, desligar -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acao {
    /// Com o modo híbrido ligado, o próprio Windows guarda a cópia no disco.
    Suspender,
    Hibernar,
    Reiniciar,
    Desligar,
}

/// Roda `f` com um privilégio do processo ligado, e o devolve como estava.
fn com_privilegio<T>(nome: PCWSTR, f: impl FnOnce() -> Result<T>) -> Result<T> {
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe { let _ = CloseHandle(self.0); }
        }
    }
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)?;
        let t = Token(t);
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, nome, &mut luid)?;
        let novo = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
        let (mut antes, mut n) = (TOKEN_PRIVILEGES::default(), 0);
        AdjustTokenPrivileges(t.0, false, Some(&novo), std::mem::size_of::<TOKEN_PRIVILEGES>() as u32, Some(&mut antes), Some(&mut n))?;
        // A chamada diz que deu certo mesmo sem dar o privilégio.
        if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
            return Err(ERROR_NOT_ALL_ASSIGNED.into());
        }
        let r = f();
        let _ = AdjustTokenPrivileges(t.0, false, Some(&antes), 0, None, None);
        r
    }
}

/// `forcar`: fecha os programas sem perguntar, e o que não foi salvo se perde. Sem ele, um programa
/// com trabalho por salvar pode segurar o desligamento, como sempre.
///
/// Suspender e hibernar só voltam quando o PC acorda.
pub fn fazer(a: Acao, forcar: bool) -> Result<()> {
    com_privilegio(SE_SHUTDOWN_NAME, || unsafe {
        let jeito = match a {
            Acao::Suspender | Acao::Hibernar => {
                // O Windows ignora o "forçar" no sono. Os despertadores continuam valendo.
                return if SetSuspendState(a == Acao::Hibernar, false, false).as_bool() { Ok(()) } else { Err(Error::from_win32()) };
            }
            Acao::Reiniciar => EWX_REBOOT,
            Acao::Desligar => EWX_POWEROFF,
        };
        ExitWindowsEx(
            if forcar { jeito | EWX_FORCE } else { jeito },
            SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED,
        )
    })
}

/// Um despertador: tira o PC do sono na hora marcada. Vale enquanto existir.
pub struct Despertador(HANDLE);

// SAFETY: um handle de timer do Windows pode ser usado e fechado de qualquer thread.
unsafe impl Send for Despertador {}

impl Despertador {
    pub fn em(espera: std::time::Duration) -> Result<Self> {
        unsafe {
            let d = Self(CreateWaitableTimerW(None, true, PCWSTR::null())?);
            // Negativo é "daqui a", em pedaços de 100 ns.
            let quando = -((espera.as_nanos() / 100).min(i64::MAX as u128) as i64);
            SetLastError(WIN32_ERROR(0));
            SetWaitableTimer(d.0, &quando, 0, None, None, true)?;
            // Marca o timer, mas avisa que este PC não sabe acordar sozinho.
            if GetLastError() == ERROR_NOT_SUPPORTED { Err(ERROR_NOT_SUPPORTED.into()) } else { Ok(d) }
        }
    }
}

impl Drop for Despertador {
    fn drop(&mut self) {
        unsafe {
            let _ = CancelWaitableTimer(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc_de_mesa_nao_mostra_bateria() {
        let s = |f, c, t| SYSTEM_POWER_STATUS { BatteryFlag: f, BatteryLifePercent: c, ACLineStatus: t, ..Default::default() };
        assert_eq!(a_carga(&s(128, 255, 1)), None);
        assert_eq!(a_carga(&s(255, 255, 255)), None);
        assert_eq!(a_carga(&s(8, 87, 1)), Some(Bateria { cento: 87, na_tomada: true }));
    }

    fn pc(f: impl FnOnce(&mut SYSTEM_POWER_CAPABILITIES)) -> Sabe {
        let mut c = SYSTEM_POWER_CAPABILITIES::default();
        f(&mut c);
        entender(&c)
    }

    #[test]
    fn cada_pc_so_mostra_o_que_tem() {
        let sim = BOOLEAN(1);
        // Um PC de mesa com a hibernação desligada.
        let mesa = pc(|c| (c.SystemS3, c.SystemS4, c.FastSystemS4) = (sim, sim, sim));
        assert!(mesa.dormir && mesa.hibernar && !mesa.hibernacao_ligada && !mesa.hibrido && !mesa.tampa && !mesa.bateria);
        assert!(!Regra::Hibernar.existe(&mesa) && !Regra::Tampa.existe(&mesa) && Regra::Dormir.existe(&mesa));
        // Um notebook com o repouso moderno: não há S3 nem híbrido.
        let note = pc(|c| (c.AoAc, c.SystemS4, c.HiberFilePresent, c.FastSystemS4, c.LidPresent, c.SystemBatteriesPresent) = (sim, sim, sim, sim, sim, sim));
        assert!(note.moderno && note.suspende() && !note.dormir && note.hibernacao_ligada && !note.hibrido && note.tampa && note.bateria);
        // Um no-break não é bateria de notebook.
        assert!(!pc(|c| (c.SystemBatteriesPresent, c.BatteriesAreShortTerm) = (sim, sim)).bateria);
    }

    #[test]
    fn valor_perigoso_nao_passa() {
        assert!(!Regra::Dormir.serve(5) && Regra::Dormir.serve(0) && Regra::Dormir.serve(60));
        assert!(!Regra::Tampa.serve(4) && Regra::BotaoLigar.serve(Botao::ApagarTela as u32) && !Regra::Hibrido.serve(2));
        assert!(mudar(Regra::Dormir, Valor { tomada: 5, bateria: 5 }).is_err(), "recusa antes de tocar no plano");
    }

    #[test]
    fn so_o_primeiro_valor_de_antes_e_guardado() {
        let mut o = Originais::new();
        assert!(lembrar(&mut o, "p", Regra::Dormir, Valor { tomada: 0, bateria: 900 }));
        assert!(!lembrar(&mut o, "p", Regra::Dormir, Valor { tomada: 600, bateria: 600 }));
        assert_eq!(o["p"][&Regra::Dormir], Valor { tomada: 0, bateria: 900 });
        let volta: Originais = serde_json::from_slice(&serde_json::to_vec(&o).unwrap()).unwrap();
        assert_eq!(volta, o);
    }

    #[test]
    fn as_regras_do_windows_sao_lidas() {
        // Só leitura: prova que os identificadores são os certos neste Windows.
        for r in [Regra::ApagarTela, Regra::Dormir, Regra::BotaoLigar, Regra::Despertadores] {
            let v = ler(r).unwrap_or_else(|e| panic!("{r:?}: {e}"));
            assert!(r.serve(v.tomada) || matches!(r, Regra::ApagarTela | Regra::Dormir), "{r:?} {v:?}");
        }
        let g = plano().unwrap();
        assert_eq!(guid(&format!("{g:?}")), Some(g), "o plano vai e volta do arquivo");
        assert!(guid("").is_none() && guid(&"-".repeat(36)).is_none());
    }

    #[test]
    fn a_hibernacao_conta_o_disco() {
        assert_eq!(precisa(100 << 30), (100u64 << 30) / 10 * 4);
        let (quer, livre) = espaco_da_hibernacao().unwrap();
        assert!(quer > 1 << 30 && livre > 0);
    }
}
