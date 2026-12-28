//! ONDE O ÍNDICE DO PC INTEIRO SE LIGA ao gerenciador de arquivos. É o único lugar: enquanto ele não existe,
//! as duas respostas são "não sei", e a janela mostra só o que ela mesma leu.
use std::path::{Path, PathBuf};

/// Os arquivos do PC com este texto no nome. `None`: ainda não há índice.
pub fn buscar(_texto: &str, _limite: usize) -> Option<Vec<PathBuf>> {
    None
}

/// Quanto há dentro desta pasta. `None`: ainda não se sabe.
pub fn tamanho_da_pasta(_caminho: &Path) -> Option<u64> {
    None
}
