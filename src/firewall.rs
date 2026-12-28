//! O Firewall do Windows pela API dele (`INetFwPolicy2`), sem abrir o `netsh` nem o PowerShell.
use std::collections::HashSet;
use windows::core::{IUnknown, Interface, Result, BSTR, VARIANT};
use windows::Win32::Foundation::{E_ACCESSDENIED, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::IEnumVARIANT;

/// As redes, com o nome que o Windows dá a cada uma.
pub const REDES: [(&str, NET_FW_PROFILE_TYPE2); 3] =
    [("Domain", NET_FW_PROFILE2_DOMAIN), ("Private", NET_FW_PROFILE2_PRIVATE), ("Public", NET_FW_PROFILE2_PUBLIC)];

fn politica() -> Result<INetFwPolicy2> {
    crate::elevacao::mta();
    unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
}

unsafe fn cada_regra(p: &INetFwPolicy2, mut f: impl FnMut(INetFwRule) -> Result<()>) -> Result<()> {
    let lista: IEnumVARIANT = p.Rules()?._NewEnum()?.cast()?;
    loop {
        let mut v = [VARIANT::default()];
        let mut n = 0;
        lista.Next(&mut v, &mut n).ok()?;
        if n == 0 { return Ok(()); }
        // Vem como VT_DISPATCH, que o crate não converte; continua sendo da variante, que o solta.
        let dentro = &v[0].as_raw().Anonymous.Anonymous;
        if dentro.vt != 9 { continue; }
        if let Some(r) = IUnknown::from_raw_borrowed(&dentro.Anonymous.pdispVal) { f(r.cast()?)?; }
    }
}

/// O Windows avisa quando bloqueia um programa novo? Uma resposta por rede.
pub fn avisa() -> Result<[bool; 3]> {
    let p = politica()?;
    let mut v = [true; 3];
    for (i, (_, rede)) in REDES.iter().enumerate() { v[i] = !unsafe { p.get_NotificationsDisabled(*rede) }?.as_bool(); }
    Ok(v)
}

/// Liga ou desliga esse aviso. O que já está como se quer não é gravado de novo.
pub fn avisar(redes: &[(NET_FW_PROFILE_TYPE2, bool)]) -> Result<()> {
    let p = politica()?;
    for &(rede, sim) in redes {
        unsafe {
            if p.get_NotificationsDisabled(rede)?.as_bool() == sim {
                p.put_NotificationsDisabled(rede, if sim { VARIANT_FALSE } else { VARIANT_TRUE })?;
            }
        }
    }
    Ok(())
}

/// Os programas que têm alguma regra, do jeito que o Windows guarda o caminho.
pub fn programas() -> Result<HashSet<String>> {
    let mut v = HashSet::new();
    unsafe { cada_regra(&politica()?, |r| { v.insert(r.ApplicationName()?.to_string()); Ok(()) })?; }
    v.remove("");
    Ok(v)
}

/// As regras de entrada com este nome e deste programa passam a permitir. Quantas eram.
pub fn permitir(nome: &str, programa: &str) -> Result<usize> {
    let mut n = 0;
    unsafe {
        cada_regra(&politica()?, |r| {
            if r.Direction()? == NET_FW_RULE_DIR_IN && r.Name()?.to_string().to_lowercase() == nome.to_lowercase()
                && r.ApplicationName()?.to_string().to_lowercase() == programa.to_lowercase() {
                r.SetAction(NET_FW_ACTION_ALLOW)?;
                n += 1;
            }
            Ok(())
        })?;
    }
    Ok(n)
}

/// Uma regra de entrada nova, já valendo. `resto` põe o que é só dela.
unsafe fn criar(p: &INetFwPolicy2, nome: &str, permite: bool, redes: i32, resto: impl FnOnce(&INetFwRule) -> Result<()>) -> Result<()> {
    let r: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
    r.SetName(&BSTR::from(nome))?;
    r.SetDirection(NET_FW_RULE_DIR_IN)?;
    r.SetAction(if permite { NET_FW_ACTION_ALLOW } else { NET_FW_ACTION_BLOCK })?;
    r.SetProfiles(redes)?;
    resto(&r)?;
    r.SetEnabled(VARIANT_TRUE)?;
    p.Rules()?.Add(&r)
}

/// A regra de um programa: qualquer protocolo, redes privadas e públicas, como o botão do Windows faz.
pub fn do_programa(nome: &str, programa: &str, permite: bool, descricao: &str) -> Result<()> {
    unsafe {
        criar(&politica()?, nome, permite, NET_FW_PROFILE2_PRIVATE.0 | NET_FW_PROFILE2_PUBLIC.0, |r| {
            r.SetApplicationName(&BSTR::from(programa))?;
            r.SetDescription(&BSTR::from(descricao))
        })
    }
}

/// Abre uma porta TCP só para a rede de casa, se a regra ainda não existe. `true`: criou agora.
pub fn porta_da_casa(nome: &str, porta: u16) -> Result<bool> {
    let p = politica()?;
    unsafe {
        if p.Rules()?.Item(&BSTR::from(nome)).is_ok() { return Ok(false); }
        criar(&p, nome, true, NET_FW_PROFILE2_ALL.0, |r| {
            // O protocolo antes da porta: sem ele o Windows recusa a porta.
            r.SetProtocol(NET_FW_IP_PROTOCOL_TCP.0)?;
            r.SetLocalPorts(&BSTR::from(porta.to_string()))?;
            r.SetRemoteAddresses(&BSTR::from("LocalSubnet"))
        })?;
    }
    Ok(true)
}

/// O motivo, para a tela.
pub fn motivo(e: &windows::core::Error, outro: &str) -> String {
    if e.code() == E_ACCESSDENIED || !crate::elevacao::elevado() { "Precisa do Matrix como administrador".into() } else { outro.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::time::Instant;

    fn roda(exe: &str, args: &[&str]) -> (f64, String) {
        let t = Instant::now();
        let s = std::process::Command::new(exe).args(args).creation_flags(0x0800_0000).output().unwrap();
        (t.elapsed().as_secs_f64() * 1000.0, String::from_utf8_lossy(&s.stdout).into_owned())
    }

    /// Só lê: a API e o PowerShell dizem o mesmo, e quanto cada um leva.
    #[test]
    #[ignore = "abre o PowerShell e lê o Firewall deste PC"]
    fn a_api_le_o_mesmo_que_o_powershell() {
        let ps = |c: &str| roda("powershell", &["-NoProfile", "-NonInteractive", "-Command", c]);
        let (antes, texto) = ps("[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; Get-NetFirewallApplicationFilter | ForEach-Object { $_.Program }");
        let t = Instant::now();
        let nossos: HashSet<String> = programas().unwrap().iter().map(|p| crate::aviso_firewall::expandir(p)).collect();
        println!("programas com regra: PowerShell {antes:.0} ms, API {:.1} ms ({} programas)", t.elapsed().as_secs_f64() * 1000.0, nossos.len());
        let deles: HashSet<String> = texto.lines().map(|l| crate::aviso_firewall::expandir(l.trim())).filter(|l| !matches!(l.as_str(), "" | "any" | "system")).collect();
        let faltam: Vec<_> = deles.iter().filter(|p| !nossos.contains(*p)).collect();
        assert!(faltam.is_empty(), "só no PowerShell: {faltam:?}");

        let (antes, texto) = ps("Get-NetFirewallProfile | ForEach-Object { \"$($_.Name)=$($_.NotifyOnListen)\" }");
        let t = Instant::now();
        let v = avisa().unwrap();
        println!("aviso ligado: PowerShell {antes:.0} ms, API {:.1} ms {v:?}", t.elapsed().as_secs_f64() * 1000.0);
        for (i, (nome, _)) in REDES.iter().enumerate() {
            let dele = texto.lines().find_map(|l| l.trim().strip_prefix(&format!("{nome}="))).unwrap();
            assert_eq!(v[i], !dele.eq_ignore_ascii_case("false"), "{nome}");
        }
    }

    /// Cria uma regra de mentira, confere com o `netsh`, muda e apaga.
    #[test]
    #[ignore = "precisa de administrador; mexe em regras de teste do Firewall"]
    fn a_regra_nasce_igual_a_do_netsh() {
        let (nome, porta, exe) = ("Matrix teste (programa)", "Matrix teste (porta)", "C:\\nao-existe\\matrix-teste.exe");
        let apagar = || for n in [nome, porta] { roda("netsh", &["advfirewall", "firewall", "delete", "rule", &format!("name={n}")]); };
        apagar();
        let t = Instant::now();
        do_programa(nome, exe, false, "teste").unwrap();
        println!("criar regra: API {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        assert!(programas().unwrap().contains(exe));
        let ver = |n: &str| roda("netsh", &["advfirewall", "firewall", "show", "rule", &format!("name={n}"), "verbose"]).1;
        let bloqueada = ver(nome);
        assert_eq!(permitir(nome, exe).unwrap(), 1);
        let liberada = ver(nome);
        assert!(porta_da_casa(porta, 8379).unwrap() && !porta_da_casa(porta, 8379).unwrap());
        let da_porta = ver(porta);
        // A do `netsh`, para comparar linha a linha.
        apagar();
        let (antes, _) = roda("netsh", &["advfirewall", "firewall", "add", "rule", &format!("name={porta}"), "dir=in", "action=allow", "protocol=TCP", "localport=8379", "remoteip=localsubnet", "profile=any"]);
        println!("criar regra: netsh {antes:.0} ms");
        let do_netsh = ver(porta);
        apagar();
        assert_ne!(bloqueada, liberada);
        assert_eq!(da_porta, do_netsh);
        assert!(!programas().unwrap().contains(exe));
    }
}
