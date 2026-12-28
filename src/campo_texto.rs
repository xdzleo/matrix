//! UM CAMPO DE UMA LINHA: o texto, o cursor e o pedaço escolhido, com as teclas que a pessoa já conhece. Só a
//! conta; quem desenha e quem lê o teclado é a janela (ver `executar_vidro`).

/// O maior caminho do Windows cabe.
const MAIOR: usize = 32_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Campo {
    letras: Vec<char>,
    cursor: usize,
    /// Onde a escolha começou; igual ao cursor: nada escolhido.
    marca: usize,
}

impl Campo {
    /// Com este texto, todo escolhido: digitar o troca.
    pub fn com(s: &str) -> Campo {
        let letras: Vec<char> = s.chars().filter(|c| !c.is_control()).take(MAIOR).collect();
        Campo { cursor: letras.len(), marca: 0, letras }
    }
    pub fn texto(&self) -> String {
        self.letras.iter().collect()
    }
    pub fn vazio(&self) -> bool {
        self.letras.is_empty()
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn no_fim(&self) -> bool {
        self.cursor == self.letras.len() && self.marca == self.cursor
    }
    /// O começo e o fim da escolha.
    pub fn escolha(&self) -> (usize, usize) {
        (self.cursor.min(self.marca), self.cursor.max(self.marca))
    }
    pub fn escolhido(&self) -> String {
        let (a, b) = self.escolha();
        self.letras[a..b].iter().collect()
    }
    /// O texto até a letra `n`, para medir onde ela cai.
    pub fn ate(&self, n: usize) -> String {
        self.letras[..n.min(self.letras.len())].iter().collect()
    }

    /// Troca o que está escolhido por `s`.
    pub fn por(&mut self, s: &str) {
        let (a, b) = self.escolha();
        let cabe = MAIOR - (self.letras.len() - (b - a));
        // Um texto de várias linhas entra numa só.
        let novas: Vec<char> = s.trim_end_matches(['\r', '\n']).chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).take(cabe).collect();
        let n = novas.len();
        self.letras.splice(a..b, novas);
        (self.cursor, self.marca) = (a + n, a + n);
    }

    /// Leva o cursor; com Shift, a escolha cresce.
    pub fn ir(&mut self, para: usize, shift: bool) {
        self.cursor = para.min(self.letras.len());
        if !shift {
            self.marca = self.cursor;
        }
    }

    pub fn tudo(&mut self) {
        (self.marca, self.cursor) = (0, self.letras.len());
    }

    /// Onde fica a letra ou, com Ctrl, a palavra vizinha. A barra de um caminho também separa.
    fn vizinha(&self, dx: i32, palavra: bool) -> usize {
        let separa = |c: char| c == ' ' || c == '\\' || c == '/';
        let mut i = self.cursor;
        if dx < 0 {
            if !palavra {
                return i.saturating_sub(1);
            }
            while i > 0 && separa(self.letras[i - 1]) {
                i -= 1;
            }
            while i > 0 && !separa(self.letras[i - 1]) {
                i -= 1;
            }
        } else {
            let n = self.letras.len();
            if !palavra {
                return (i + 1).min(n);
            }
            while i < n && !separa(self.letras[i]) {
                i += 1;
            }
            while i < n && separa(self.letras[i]) {
                i += 1;
            }
        }
        i
    }

    pub fn andar(&mut self, dx: i32, shift: bool, palavra: bool) {
        let (a, b) = self.escolha();
        // Com algo escolhido, a seta só larga a escolha, na ponta dela.
        let para = if a != b && !shift && !palavra { if dx < 0 { a } else { b } } else { self.vizinha(dx, palavra) };
        self.ir(para, shift);
    }

    /// Backspace (-1) e Delete (1).
    pub fn apagar(&mut self, dx: i32, palavra: bool) {
        if self.cursor == self.marca {
            self.marca = self.vizinha(dx, palavra);
        }
        self.por("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digitar_andar_e_apagar() {
        let mut c = Campo::com("antigo");
        assert_eq!(c.escolhido(), "antigo");
        c.por("cmd /k dir");
        assert!(c.texto() == "cmd /k dir" && c.no_fim());
        c.andar(-1, false, true);
        assert_eq!(c.ate(c.cursor()), "cmd /k ");
        c.andar(-1, true, true);
        assert_eq!(c.escolhido(), "k ");
        c.andar(-1, false, false);
        assert_eq!((c.cursor(), c.escolhido()), (5, String::new()));
        c.apagar(1, false);
        c.apagar(-1, false);
        assert_eq!(c.texto(), "cmd  dir");
        c.ir(0, false);
        c.apagar(-1, true);
        assert_eq!(c.texto(), "cmd  dir");
        c.tudo();
        c.apagar(-1, false);
        assert!(c.vazio());
    }

    #[test]
    fn o_que_se_cola_entra_numa_linha() {
        let mut c = Campo::default();
        c.por("C:\\um\r\ndois\r\n");
        assert_eq!(c.texto(), "C:\\um dois");
        c.apagar(-1, true);
        assert_eq!(c.texto(), "C:\\um ");
        c.por(&"é".repeat(MAIOR * 2));
        assert_eq!(c.texto().chars().count(), MAIOR);
        c.andar(1, false, true);
        assert!(c.no_fim());
    }
}
