//! A conta e a senha no formato em que o Windows as espera (`KERB_INTERACTIVE_UNLOCK_LOGON`): a
//! estrutura e, logo depois dela, os três textos, com os ponteiros valendo como distâncias.
use windows::core::{Result, PSTR, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::Authentication::Identity::*;
use zeroize::Zeroizing;

pub struct Conta {
    pub usuario: String,
    pub dominio: String,
    pub senha: Zeroizing<String>,
}

pub fn montar(c: &Conta, destrancar: bool) -> Zeroizing<Vec<u8>> {
    const CABECA: usize = std::mem::size_of::<KERB_INTERACTIVE_UNLOCK_LOGON>();
    let mut k = KERB_INTERACTIVE_UNLOCK_LOGON::default();
    k.Logon.MessageType = if destrancar { KerbWorkstationUnlockLogon } else { KerbInteractiveLogon };
    let mut b = Zeroizing::new(vec![0u8; CABECA]);
    for (campo, texto) in [(&mut k.Logon.LogonDomainName, &c.dominio), (&mut k.Logon.UserName, &c.usuario), (&mut k.Logon.Password, &*c.senha)] {
        let onde = b.len();
        // Crescer deixaria um pedaço da senha para trás na memória: reserva antes.
        let letras = Zeroizing::new(texto.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
        let mut maior = Zeroizing::new(Vec::with_capacity(onde + letras.len()));
        maior.extend_from_slice(&b);
        maior.extend_from_slice(&letras);
        b = maior;
        *campo = LSA_UNICODE_STRING { Length: letras.len() as u16, MaximumLength: letras.len() as u16, Buffer: PWSTR(onde as *mut u16) };
    }
    // SAFETY: a estrutura é só números, e `b` tem pelo menos o tamanho dela.
    unsafe { std::ptr::copy_nonoverlapping(&k as *const _ as *const u8, b.as_mut_ptr(), CABECA) };
    b
}

/// O número do "Negotiate", que escolhe sozinho entre conta local e de domínio.
pub fn negociador() -> Result<u32> {
    unsafe {
        let mut h = HANDLE::default();
        LsaConnectUntrusted(&mut h).ok()?;
        let mut nome = *b"Negotiate";
        let (t, mut n) = (LSA_STRING { Length: nome.len() as u16, MaximumLength: nome.len() as u16, Buffer: PSTR(nome.as_mut_ptr()) }, 0);
        let r = LsaLookupAuthenticationPackage(h, &t, &mut n).ok();
        let _ = LsaDeregisterLogonProcess(h);
        r.map(|()| n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_textos_ficam_onde_a_estrutura_diz() {
        let c = Conta { usuario: "zé".into(), dominio: "PC".into(), senha: Zeroizing::new("s3nhá".into()) };
        for (destrancar, tipo) in [(false, 2), (true, 7)] {
            let b = montar(&c, destrancar);
            let k = unsafe { std::ptr::read_unaligned(b.as_ptr() as *const KERB_INTERACTIVE_UNLOCK_LOGON) };
            assert_eq!(k.Logon.MessageType.0, tipo);
            for (campo, quer) in [(k.Logon.LogonDomainName, "PC"), (k.Logon.UserName, "zé"), (k.Logon.Password, "s3nhá")] {
                let de = campo.Buffer.0 as usize;
                let t: Vec<u16> = b[de..de + campo.Length as usize].chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
                assert_eq!(String::from_utf16(&t).unwrap(), quer);
            }
        }
    }

    #[test]
    fn conta_sem_senha_vai_com_o_campo_vazio() {
        let b = montar(&Conta { usuario: "a".into(), dominio: "b".into(), senha: Default::default() }, true);
        let k = unsafe { std::ptr::read_unaligned(b.as_ptr() as *const KERB_INTERACTIVE_UNLOCK_LOGON) };
        assert_eq!((k.Logon.Password.Length, k.Logon.Password.Buffer.0 as usize), (0, b.len()));
    }

    #[test]
    fn o_windows_conhece_o_negociador() {
        negociador().unwrap();
    }
}
