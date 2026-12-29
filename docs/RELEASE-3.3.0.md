# Matrix 3.3.0 — a área de trabalho também é Matrix, e tudo baixa, instala e abre mais rápido

> Da 3.2.0 em diante, atualize pelo menu do Matrix. Na 3.1 ou antes, instale pelo Setup, por cima da versão que você
> tem. Contas, jogos, capas e ajustes continuam onde estavam.

## Downloads e instalação

- **Real-Debrid por várias conexões.** Cada arquivo vinha por uma só. Agora o Matrix abre quantas o Real-Debrid aceitar,
  enquanto a velocidade subir, e já prepara o arquivo seguinte antes de o atual acabar.
- **Downloads diz o que está acontecendo**: enviando, na fila, baixando lá, gerando o link ou baixando para cá, com
  velocidade, tempo restante e conexões. Se falhar, mostra o motivo.
- **Repacks da FitGirl instalam até três partes ao mesmo tempo.** Com um jogo aberto, a instalação fica só com o
  processador que sobra.

| Medido no mesmo PC | 3.2.5 | 3.3.0 |
|---|---|---|
| Baixar 400 MB, com 10 MB/s por conexão (servidor de teste) | 58,9 s | 8,9 s |
| Começar a baixar, no pior caso (servidor de teste) | 18,9 s | cerca de 2 s |
| Desempacotar cinco partes de um repack | 2 min 29 s | 1 min 18 s |
| Attack on Titan 2, do clique à primeira imagem | 1,05 s | 0,75 s |

## Jogos

- **Alguns jogos abrem mais rápido**: os que perdem tempo procurando controles antes da primeira imagem. Nos outros seis
  jogos medidos, o ganho foi mínimo ou nenhum.
- **Tela cheia sem borda no lugar da exclusiva** (opção), nos jogos Unreal e Unity abertos pelo Matrix: o menu, os avisos e
  o Alt+Tab aparecem por cima do jogo.
- **Modo jogo** (opção, experimental): com um jogo aberto, os programas parados no fundo gastam menos processador.
- **Conquistas na hora**: em cracks e emuladores, o Matrix é avisado pelo Windows quando o arquivo muda, em vez de ficar
  olhando.
- **Quick resume, ainda experimental**: o jogo vai inteiro para o SSD, e desligar pelo Matrix com um jogo guardado hiberna o
  PC, para ele voltar de onde parou.

## A área de trabalho do Matrix

Tudo em vidro, com mouse, teclado e controle. **Estas opções vêm desligadas**: ligue as que quiser em Configurações.

- **B na tela inicial abre a área de trabalho**, em qualquer tema. O botão Xbox ou PS traz o Matrix de volta.
- **Arquivos do Matrix no Win+E**: copiar, mover, renomear, arrastar entre programas e mandar para a Lixeira.
- **Área de trabalho própria**, com papel de parede e ícones em cada tela.
- **Alt+Tab e Win+Tab** com a imagem ao vivo de cada janela.
- **Win+setas e atalhos de janela**: metades, quartos, o outro monitor, e mover ou esticar de qualquer ponto.
- **Win+V** com o que foi copiado, **Win+R** com histórico e sugestões, e **Win+Shift+S** para recortar a tela.
- **Win+A** com volume, brilho, Wi-Fi, Bluetooth e energia.
- **Avisos dos outros programas** e **ícones de perto do relógio** na barra do Matrix.

Estas já vêm ligadas, e dá para desligar:

- **Arquivos na busca do menu Iniciar**: acha pelo nome qualquer arquivo dos discos do PC. A lista fica só no seu PC.
- **Arranjos ao arrastar janelas**: leve a janela ao alto da tela e escolha o pedaço.
- **App abre na tela em que você está**, com duas telas ou mais.

E também: **gerenciador de tarefas** pelo controle e **desinstalar programas** sem sair do Matrix.

## Tela de bloqueio

- **Consertada a tela do Windows que voltava no lugar da do Matrix.** Se o PC desligasse sozinho algumas vezes, o Matrix
  desistia da própria tela de entrada para sempre.
- **Criar ou trocar o PIN agora vale também na entrada do Windows**, e o Matrix avisa se não conseguir.
- Se a senha do Windows mudou, ele pede a nova.

## Consertos

- **"Atualizar" pelo menu recusava o pacote baixado**, por causa do nome de dois arquivos de licença. O desta versão passa.
- Animações do Matrix podiam derrubar o compositor do Windows, e a tela piscava ou apagava por um instante.

## O que saber

- **O Real-Debrid foi medido com um servidor de teste**, e não com uma conta de verdade. Se uma conexão só já enchia a sua
  internet, a velocidade máxima não muda. Cada download pode usar até 128 MB de RAM.
- **A instalação da FitGirl foi medida com um repack**, e ainda não até o fim do instalador dela. Comece por um jogo pequeno.
- **Hibernar com um jogo guardado ainda não foi testado num PC sendo desligado de verdade.** Salve antes de trocar de jogo
  ou desligar. Reiniciar fecha os guardados.
- A tela do Windows ainda pode piscar antes da nossa ao ligar ou bloquear o PC.
- Em jogo com anti-cheat, os atalhos continuam sendo os do Windows, a não ser que você mude isso.

## Código aberto

O Matrix é software livre, sob a GPL-3.0. A busca, a leitura e a animação do menu Iniciar, o vidro e as molas da barra, as
prévias ao vivo e parte do controle de janelas vêm do [Smooth](https://github.com/fursonek/smooth), de fursonek. Obrigado!

O Matrix não é afiliado à NVIDIA, à Microsoft, à Sony, à Valve, à Epic nem às outras marcas citadas, nem ao filme de
mesmo nome. As marcas são dos seus donos.
