//! A vigia dos downloads da Steam sem nenhum em curso. Só lê, e só roda assim. Só medição.
use super::*;
#[test]
#[ignore = "medição: scripts/medir-conquistas.sh parado"]
fn downloads_parados() {
    let Some(steam) = crate::installed::steam_root() else { println!("MEDIDA steam: sem Steam aqui"); return };
    // Com um em curso, a vigia abriria o auxiliar que fala com a Steam.
    if !varrer(&crate::installed::steam_libraries(&steam), &mut HashMap::new()).is_empty() { println!("MEDIDA steam: há download em curso, não medido"); return; }
    println!("steam aberta: {}", steam_aberta());
    let r: Compartilhado = Arc::default();
    std::thread::spawn(move || vigiar(r));
    std::thread::sleep(Duration::from_secs(5));
    crate::conquistas_medida::parado("steam");
}
