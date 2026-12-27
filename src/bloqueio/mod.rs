//! O BLOQUEIO E A ENERGIA DO MATRIX.
//!
//! O QUE É: uma tela de bloqueio nossa, numa área de trabalho só dela (`area`), do jeito que o
//! próprio Windows faz com a dele: na nossa não existe barra, tecla Windows, Alt+Tab, aviso nem
//! janela de outro programa. E o comando da energia (`energia`), direto nas chamadas do sistema.
//!
//! O QUE CONTINUA DO WINDOWS, porque programa nenhum pode tomar: o Ctrl+Alt+Del, o Win+L, a entrada
//! ao ligar o PC e o ato de suspender em si. Um programa com acesso à sua conta também pode voltar à
//! área de trabalho: isto protege de quem está na frente do PC, não de um vírus.
//!
//! SE ALGO DER ERRADO, TRANCA: a tela roda num processo, e um guarda noutro. Ela só sai da frente
//! dizendo o código de quem entrou certo; qualquer outro fim (travou, foi morta) chama o bloqueio
//! do Windows (`area::seguro`).
//!
//! `ajustes`, `chamar`, `energia` e `senha` são também do Matrix; `no_matrix` são as Configurações
//! dele, e o resto é só do `matrix_bloqueio.exe`.
#[allow(dead_code)]
pub mod ajustes;
#[allow(dead_code)]
pub mod chamar;
pub mod energia;
pub mod no_matrix;
#[allow(dead_code)]
pub mod senha;
