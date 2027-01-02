//! ESPERAR UM FIO QUE PODE TER SIDO MORTO. Quando o programa termina, o Windows encerra os outros fios antes de soltar o
//! que a thread da tela guardava. O `join` do Rust espera que o fio tenha entregado um resultado: o morto não entregou,
//! e fechar o Matrix acabava em pânico, como se ele tivesse caído. Aqui só se espera o fio sair, e nunca para sempre.
use std::os::windows::io::AsRawHandle;
use windows::Win32::{Foundation::HANDLE, System::Threading::WaitForSingleObject};

pub fn esperar(t: std::thread::JoinHandle<()>) {
    unsafe { WaitForSingleObject(HANDLE(t.as_raw_handle()), 2000); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn o_fio_morto_nao_derruba_ninguem() {
        let t = std::time::Instant::now();
        super::esperar(std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_millis(50))));
        assert!(t.elapsed().as_millis() >= 50);
        // Sai sem passar pelo fim do Rust, como os que o Windows encerra.
        super::esperar(std::thread::spawn(|| unsafe { windows::Win32::System::Threading::ExitThread(0) }));
        assert!(t.elapsed().as_millis() < 1500);
    }
}
