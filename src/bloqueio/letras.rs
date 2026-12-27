//! As letras da casa, só neste processo: nada é instalado no Windows.
use windows::Win32::Graphics::Gdi::AddFontMemResourceEx;

pub fn registrar_fontes() {
    static UMA_VEZ: std::sync::Once = std::sync::Once::new();
    UMA_VEZ.call_once(|| {
        for f in [
            &include_bytes!("../../assets/console/fontes/tungsten-sans-regular.ttf")[..],
            include_bytes!("../../assets/console/fontes/tungsten-sans-medium.ttf"),
            include_bytes!("../../assets/console/fontes/tungsten-sans-semibold.ttf"),
        ] {
            let mut n = 0;
            unsafe { AddFontMemResourceEx(f.as_ptr().cast(), f.len() as u32, None, &mut n) };
        }
    });
}
