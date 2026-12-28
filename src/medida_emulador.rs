//! O vigia de um emulador aberto por fora, olhando este próprio processo. Só medição.
use super::*;
#[test]
#[ignore = "medição: scripts/medir-conquistas.sh parado"]
fn emulador_parado() {
    let v = Vigia::novo(std::process::id(), std::env::current_exe().unwrap());
    std::thread::sleep(Duration::from_secs(3));
    crate::conquistas_medida::parado("emulador");
    drop(v);
}
