# Matrix 3.3.3 — a barra do Windows não escapa mais por cima do Matrix

> Da 3.2.0 em diante, atualize pelo menu do Matrix. Na 3.1 ou antes, instale pelo Setup, por cima da versão que você
> tem. Contas, jogos, capas e ajustes continuam onde estavam.

## Barra de tarefas

- **A barra do Windows às vezes aparecia e ficava na tela.** Agora o Matrix a esconde de novo na hora.
- **Ela não pisca mais** quando uma janela troca com outra ou um programa abre e fecha rápido.
- **Às vezes não ficava barra nenhuma** ao ir para a área de trabalho com o B. Agora a do Matrix aparece.
- **Se a peça que esconde a barra não carregar**, o Matrix tenta de novo, em vez de desistir até ser reaberto.
- **Com a área de trabalho do Matrix ligada, a barra é sempre a dele**, mesmo saindo pelo mouse ou pelo Alt+Tab. Sem essa
  opção, sair pelo mouse continua trazendo a do Windows.

## Mais rápido

- **Ficha do jogo:** a API gráfica (DX11, DX12, Vulkan) e o tamanho da pasta aparecem antes, e o Matrix não carrega mais o
  executável inteiro na memória para isso.
- **Primeira abertura num PC:** uma biblioteca da Steam em outro PC, desligado, não segura mais a tela. Os jogos dela entram
  depois.

| | 3.3.2 | 3.3.3 |
|---|---|---|
| Descobrir a API de 28 jogos, medido no mesmo PC | 1,6 s | 0,1 s |
| Espera na primeira abertura, com essa biblioteca desligada | 21 s | no máximo 1 s |

## O que saber

- A espera de 21 s é o prazo do Windows, medido à parte. A primeira abertura inteira não foi medida.
- Se a barra do Windows ainda aparecer, conte o que você tinha acabado de fazer.

O Matrix é software livre, sob a GPL-3.0, e não é afiliado às marcas citadas.
