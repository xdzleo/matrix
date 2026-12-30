# Matrix 3.3.4 — PC desligado e fonte fora do ar não seguram mais a tela

> Da 3.2.0 em diante, atualize pelo menu do Matrix. Na 3.1 ou antes, instale pelo Setup, por cima da versão que você
> tem. Contas, jogos, capas e ajustes continuam onde estavam.

## Mais rápido

- **Atualizar as fontes baixa só o que mudou.** Antes, cada fonte vinha inteira, uma atrás da outra, e o catálogo era
  montado de novo mesmo com tudo igual.
- **Fonte fora do ar** não prende mais as outras.
- **Abrir o Matrix com uma pasta de jogos num PC desligado** não segura mais a tela. Os jogos dessa pasta entram depois.
- **Abrir a ficha de um jogo que está num PC desligado** não congela mais a tela.

| | 3.3.3 | 3.3.4 |
|---|---|---|
| Atualizar 26 fontes, nada mudou, rede boa | 11,2 s | 0,33 s |
| Atualizar 26 fontes, nada mudou, rede lenta | 36 s | 1,2 s |
| O mesmo em rede boa, com mais 2 fontes fora do ar | uns 53 s | 5 s |
| Primeira imagem, com a pasta em PC desligado | 21 s | 1,3 a 2,8 s |
| Ficha de jogo em PC desligado | 21 s | menos de 1 ms |

## O que saber

- A primeira atualização das fontes nesta versão ainda baixa tudo. A partir da segunda, só o que mudou.
- As fontes foram medidas com cópias de fontes reais e uma rede simulada. O tempo da 3.3.3 soma partes medidas em separado.
- Fonte cujo servidor não sabe dizer se mudou continua vindo inteira.

O Matrix é software livre, sob a GPL-3.0, e não é afiliado às marcas citadas.
