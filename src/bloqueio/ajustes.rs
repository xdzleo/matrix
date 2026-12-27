//! O que a pessoa escolheu para o bloqueio. Tudo desligado até ela ligar.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entrada {
    #[default]
    Pin,
    /// A senha da conta do Windows.
    Windows,
    /// Qualquer tecla abre: é um descanso de tela, não uma tranca.
    Livre,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tema {
    /// O que o papel de parede pedir.
    #[default]
    Auto,
    Escuro,
    Claro,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    /// O bloqueio do Matrix no lugar do do Windows.
    pub ligado: bool,
    pub entrada: Entrada,
    pub tema: Tema,
    /// Quanto o papel borra com o painel da senha aberto, de 0 a 100.
    pub desfoque: u8,
    /// Outra imagem no lugar do papel de parede da área de trabalho.
    pub papel: Option<PathBuf>,
    pub musica: bool,
    pub rede: bool,
    pub bateria: bool,
    /// Os botões de suspender, reiniciar e desligar na tela de bloqueio.
    pub botoes: bool,
    pub animar: bool,
    /// Trancar depois de tantos minutos sem ninguém mexer; 0 é nunca.
    pub minutos: u32,
    /// Trancar antes de o PC dormir.
    pub ao_dormir: bool,
    /// Trancar quando a tampa fecha, mesmo que ele não durma.
    pub na_tampa: bool,
    /// Abrir o Matrix depois de entrar, em vez de voltar para onde estava.
    pub abrir_matrix: bool,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            ligado: false,
            entrada: Entrada::Pin,
            tema: Tema::Auto,
            desfoque: 60,
            papel: None,
            musica: true,
            rede: true,
            bateria: true,
            botoes: true,
            animar: true,
            minutos: 0,
            ao_dormir: true,
            na_tampa: true,
            abrir_matrix: false,
        }
    }
}

pub fn pasta() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("Vitrine")
}

pub fn arquivo() -> PathBuf {
    pasta().join("bloqueio.json")
}

impl Ajustes {
    pub fn ler() -> Self {
        Self::ler_de(&arquivo())
    }

    pub(super) fn ler_de(p: &Path) -> Self {
        std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn gravar(&self) -> std::io::Result<()> {
        self.gravar_em(&arquivo())
    }

    pub(super) fn gravar_em(&self, p: &Path) -> std::io::Result<()> {
        gravar_json(p, self)
    }

    /// O jeito de entrar que vale agora. Escolheu PIN e ele não existe (ou o arquivo sumiu):
    /// pede a senha do Windows, nunca abre sozinho.
    pub fn entrada_de_verdade(&self, tem_pin: bool) -> Entrada {
        match self.entrada {
            Entrada::Pin if !tem_pin => Entrada::Windows,
            e => e,
        }
    }
}

/// Grava ao lado e troca de nome: um desligamento no meio deixa o arquivo antigo inteiro.
pub(super) fn gravar_json<T: Serialize>(p: &Path, v: &T) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let novo = p.with_extension(format!("{}.novo", std::process::id()));
    std::fs::write(&novo, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(&novo, p).inspect_err(|_| drop(std::fs::remove_file(&novo)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vem_desligado_e_arquivo_velho_ou_estragado_nao_atrapalha() {
        let p = std::env::temp_dir().join(format!("matrix-bloqueio-{}.json", std::process::id()));
        assert_eq!(Ajustes::ler_de(&p), Ajustes::default());
        assert!(!Ajustes::default().ligado && Ajustes::default().minutos == 0);
        std::fs::write(&p, br#"{"ligado":true,"coisa_nova":3}"#).unwrap();
        let a = Ajustes::ler_de(&p);
        assert!(a.ligado && a.entrada == Entrada::Pin && a.desfoque == 60);
        let b = Ajustes { tema: Tema::Claro, minutos: 5, ..a };
        b.gravar_em(&p).unwrap();
        assert_eq!(Ajustes::ler_de(&p), b);
        std::fs::write(&p, b"{").unwrap();
        assert_eq!(Ajustes::ler_de(&p), Ajustes::default());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn pin_que_sumiu_pede_a_senha_do_windows() {
        let a = Ajustes::default();
        assert_eq!(a.entrada_de_verdade(true), Entrada::Pin);
        assert_eq!(a.entrada_de_verdade(false), Entrada::Windows);
        assert_eq!(Ajustes { entrada: Entrada::Livre, ..a }.entrada_de_verdade(false), Entrada::Livre);
    }
}
