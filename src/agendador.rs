//! O Agendador de Tarefas do Windows pela API dele: o `schtasks.exe` é um programa a mais para abrir.
//!
//! Serve ao Matrix (`elevacao.rs`) e ao ajudante do sensor (`bin/vitrine_sensor.rs`). As tarefas vêm
//! pelo caminho a partir da raiz: `Vitrine\Login`.

use windows::core::{BSTR, VARIANT};
use windows::Win32::System::{Com::*, TaskScheduler::*};

/// O COM valendo em qualquer thread deste processo, sem mexer nas que já escolheram o seu.
pub fn mta() {
    static UMA_VEZ: std::sync::Once = std::sync::Once::new();
    UMA_VEZ.call_once(|| unsafe { let _ = CoIncrementMTAUsage(); });
}

/// A raiz do Agendador.
pub fn raiz() -> windows::core::Result<ITaskFolder> {
    mta();
    unsafe {
        let servico: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        servico.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
        servico.GetFolder(&BSTR::from("\\"))
    }
}

/// Cria a tarefa, ou refaz a que existe. A conta e o tipo de logon vêm no XML.
pub fn gravar(tarefa: &str, xml: &str) -> Result<(), String> {
    raiz().and_then(|a| unsafe {
        a.RegisterTask(&BSTR::from(tarefa), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &VARIANT::default(), &VARIANT::default(), TASK_LOGON_INTERACTIVE_TOKEN, &VARIANT::default())
    }).map(|_| ()).map_err(|e| e.message())
}

pub fn apagar(tarefa: &str) -> Result<(), String> {
    raiz().and_then(|a| unsafe { a.DeleteTask(&BSTR::from(tarefa), 0) }).map_err(|e| e.message())
}
