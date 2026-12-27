//! Explicit, confirmed power requests only. Windows retains normal app vetoes.
use crate::bloqueio::chamar::dormir;
use crate::bloqueio::energia::{fazer, Acao};
use crate::console_model::PowerAction;

pub fn execute(action: PowerAction) -> windows::core::Result<()> {
    let a = match action {
        PowerAction::Exit | PowerAction::CloseGame | PowerAction::Hide => return Ok(()),
        PowerAction::Repouso => return dormir(Acao::Suspender),
        PowerAction::Restart => Acao::Reiniciar,
        PowerAction::Shutdown => Acao::Desligar,
    };
    // Deliberately not forced: unsaved apps can veto shutdown.
    fazer(a, false)
}
