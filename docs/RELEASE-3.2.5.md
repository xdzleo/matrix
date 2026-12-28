# Matrix 3.2.5 — os jogos abrem na tela, e os de fora também contam

> Da 3.2.0 em diante, atualize pelo menu do Matrix. Na 3.1 ou antes, instale pelo Setup, por cima da versão que você
> tem. Contas, jogos, capas e ajustes continuam onde estavam.

## Jogos que abriam e não apareciam

- **Consertado o jogo que abria atrás do Matrix, ficava minimizado ou caía ao abrir.** A peça que segura a tela cheia
  derrubava alguns jogos; ela foi refeita.
- **Contrato da Steam na tela do Matrix.** Quando a Steam espera você aceitar um contrato, o Matrix avisa e mostra o botão,
  em vez de ficar em "abrindo" para sempre.
- **Se o jogo fechar sozinho, o Matrix diz**, com o motivo quando o Windows ou a loja informam um.
- Jogos com launcher próprio passam direto por ele quando dá.

## Jogos abertos por fora

- **Abriu pela Steam, por um atalho ou pelo `.exe`? O Matrix reconhece** e liga o tempo jogado, o menu por cima e as
  conquistas. No teste, ele percebeu o jogo em 94 ms depois da janela (antes, 1.392 ms).
- A lista de executáveis conhecidos se atualiza sozinha.

## Conquistas

- **Mais jogos instalados por repack mostram as conquistas**: o Matrix descobre sozinho como cada um guarda as dele e
  prepara o que faltar, inclusive em jogos da EA. Os saves não são tocados.

## Ficha do jogo

- **Ligar e desligar o DLSS 5** sem remover o mod.
- **Desinstalar o jogo** direto da ficha, com confirmação.

## A barra e o menu Iniciar

- **O seu cartão do Xbox na barra**, com gamertag e gamerscore.
- **O ícone do Matrix na barra volta para a tela inicial**, e a tecla Windows abre o menu Iniciar do Matrix.

## Clássicos

- Sumiram os jogos repetidos, com o mesmo nome e a mesma capa, e os que apareciam no console errado.

## Mais rápido por dentro

O Matrix fala direto com o Windows onde antes abria PowerShell, `netsh`, `schtasks`, `reg` e `curl`. Medido no mesmo PC:

| | 3.2.4 | 3.2.5 |
|---|---|---|
| Perguntar à fila da Loja do Windows | 174 ms | 2,5 ms |
| Ver os programas liberados no Firewall | 702 ms | 9,6 ms |
| Criar uma tarefa do Windows | 22 ms | 4 ms |
| Buscar conquistas no Exophase | 53 ms | 13 ms |

## O que saber

- Ligar e desligar o DLSS 5, desinstalar pela ficha e instalar pela Loja do Windows foram conferidos em testes, e ainda não
  com um jogo de verdade.
- As conquistas de jogos da EA também foram testadas só com um jogo de mentira.
- O quick resume continua experimental: salve antes de trocar de jogo.

## Código aberto

O Matrix é software livre, sob a GPL-3.0. A busca, a leitura e a animação do menu Iniciar, o vidro e as molas da barra, as
prévias ao vivo e parte do controle de janelas vêm do [Smooth](https://github.com/fursonek/smooth), de fursonek. Obrigado!

O Matrix não é afiliado à NVIDIA, à Microsoft, à Sony, à Valve, à Epic nem às outras marcas citadas, nem ao filme de
mesmo nome. As marcas são dos seus donos.
