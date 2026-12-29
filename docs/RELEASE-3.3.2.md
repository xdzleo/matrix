# Matrix 3.3.2 — o catálogo abre na hora, e o controle não se perde mais

> Da 3.2.0 em diante, atualize pelo menu do Matrix. Na 3.1 ou antes, instale pelo Setup, por cima da versão que você
> tem. Contas, jogos, capas e ajustes continuam onde estavam.

## Mais rápido

- **O catálogo fica guardado pronto.** Antes ele era montado de novo toda vez que o Matrix abria. Agora isso só acontece
  quando uma fonte muda.
- **Ao ligar o PC, o Matrix sai do fim da fila do disco** até a primeira imagem, e depois cede a vez aos outros programas.
- **Biblioteca da Steam em outro PC, desligado, não congela mais a ficha do jogo** nem atrasa um jogo que está neste PC.

| Medido no mesmo PC | 3.3.1 | 3.3.2 |
|---|---|---|
| Catálogo pronto para a tela (26 fontes, 139.732 jogos) | 5,9 s | 0,29 s |
| Do login à primeira imagem (login imitado) | 6,0 s | 1,3 s |
| Consultar a biblioteca de um PC desligado | 21 s | menos de 1 ms |

## Consertos

- **O controle parava de responder do nada.** Se a leitura dele fica muda, o Matrix agora troca de caminho sozinho, e não
  fica mais preso a um aparelho que não manda nada.
- Biblioteca da Steam escrita direto como pasta de rede (`\\pc\jogos`) não aparecia.

## O que saber

- O catálogo guardado ocupa espaço em disco: 80 MB com 26 fontes.
- O conserto do controle foi testado com um controle virtual. Se o seu ainda se perder, conte qual é e se ele volta sozinho.
- O tempo ao ligar o PC foi medido imitando o login; o ganho no seu PC pode ser menor.
- A primeira abertura num PC novo ainda espera uma biblioteca de rede que não responde.

O Matrix é software livre, sob a GPL-3.0, e não é afiliado às marcas citadas.
