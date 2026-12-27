//! O que a tela de bloqueio mostra do PC: a rede, a bateria e a música. Lido fora da janela.
use super::ajustes::Ajustes;
use std::sync::Arc;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Sessao, GlobalSystemMediaTransportControlsSessionManager as Gerente,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Tocando,
};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rede {
    pub no_ar: bool,
    pub nome: String,
    pub sem_fio: bool,
    /// De 0 a 4.
    pub barras: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bateria {
    pub cento: u8,
    pub na_tomada: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Musica {
    pub titulo: String,
    pub artista: String,
    pub tocando: bool,
    /// O arquivo da capa, como o tocador o deu.
    pub capa: Option<Arc<Vec<u8>>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dados {
    pub rede: Option<Rede>,
    pub bateria: Option<Bateria>,
    pub musica: Option<Musica>,
}

fn rede() -> Rede {
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return Rede::default() };
    Rede {
        no_ar: p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess),
        nome: p.ProfileName().map(|s| s.to_string()).unwrap_or_default(),
        sem_fio: p.IsWlanConnectionProfile().unwrap_or(false),
        barras: p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4),
    }
}

fn bateria() -> Option<Bateria> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    entender(&s)
}

fn entender(s: &SYSTEM_POWER_STATUS) -> Option<Bateria> {
    // 128 é "sem bateria"; 255 é "não sei".
    (s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100).then_some(Bateria { cento: s.BatteryLifePercent, na_tomada: s.ACLineStatus == 1 })
}

fn sessao() -> Option<Sessao> {
    Gerente::RequestAsync().and_then(|r| r.get()).ok()?.GetCurrentSession().ok()
}

fn musica(antes: Option<&Musica>) -> Option<Musica> {
    let s = sessao()?;
    let p = s.TryGetMediaPropertiesAsync().and_then(|r| r.get()).ok()?;
    let titulo = p.Title().map(|t| t.to_string()).ok().filter(|t| !t.is_empty())?;
    let artista = p.Artist().map(|t| t.to_string()).unwrap_or_default();
    let tocando = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|e| e == Tocando::Playing);
    // A capa só é lida de novo quando a música muda; às vezes ela chega depois do nome.
    let capa = antes.filter(|a| a.titulo == titulo && a.artista == artista).and_then(|a| a.capa.clone()).or_else(|| {
        let ler = || -> windows::core::Result<Vec<u8>> {
            let s = p.Thumbnail()?.OpenReadAsync()?.get()?;
            let r = DataReader::CreateDataReader(&s)?;
            let n = r.LoadAsync(s.Size()?.min(16 << 20) as u32)?.get()?;
            let mut b = vec![0u8; n as usize];
            r.ReadBytes(&mut b)?;
            Ok(b)
        };
        ler().ok().filter(|b| !b.is_empty()).map(Arc::new)
    });
    Some(Musica { titulo, artista, tocando, capa })
}

impl Dados {
    pub fn ler(a: &Ajustes, antes: &Dados) -> Self {
        Self {
            rede: a.rede.then(rede),
            bateria: if a.bateria { bateria() } else { None },
            musica: if a.musica { musica(antes.musica.as_ref()) } else { None },
        }
    }
}

/// Anterior, tocar ou pausar, próxima.
pub fn mandar(botao: usize) {
    let Some(s) = sessao() else { return };
    let _ = match botao {
        0 => s.TrySkipPreviousAsync(),
        1 => s.TryTogglePlayPauseAsync(),
        _ => s.TrySkipNextAsync(),
    }
    .and_then(|r| r.get());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc_de_mesa_nao_mostra_bateria() {
        let s = |f, c, t| SYSTEM_POWER_STATUS { BatteryFlag: f, BatteryLifePercent: c, ACLineStatus: t, ..Default::default() };
        assert_eq!(entender(&s(128, 255, 1)), None);
        assert_eq!(entender(&s(255, 255, 255)), None);
        assert_eq!(entender(&s(8, 87, 1)), Some(Bateria { cento: 87, na_tomada: true }));
    }
}
