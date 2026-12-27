# Changelog do SurfaceApp

Todas as versões registradas, da mais nova para a mais antiga, com o que cada uma adicionou.

## v0.6.5 — 27/12/2026

- **Compatível com todos os Surface Books da Microsoft**: 1, 2 e 3, telas 13,5" (3000×2000) e 15" (3240×2160). O modelo é detectado no sistema e as resoluções continuam vindo dos modos reais do driver, para qualquer tamanho de tela.
- **Windows 11 preferencial, Windows 10 suportado**: no Windows 11 funciona tudo, sem aviso. No Windows 10, recurso que só existe no 11 não aparece e não tenta funcionar; em Sistema & Logs fica a opção "Somente Windows 11" explicando, com modelo e Windows detectados.
- **Linux e outros sistemas**: download continua possível, e o zip traz `surfaceapp-linux.sh`, que reconhece o sistema e avisa que infelizmente só funciona no Windows.
- **Conexão de IA genérica**: a ponte/API local agora é apresentada como conectar qualquer IA, não uma específica. Mesma API local com token, só em 127.0.0.1.
- **Animações conferidas e corrigidas**: menu lateral, widgets, botões e interruptores já animavam com interpolação suave; as abas segmentadas de Modo Jogo e Sistema & Logs, que trocavam seco, passaram a animar igual. Sem peso novo, continua leve.
- Executável recompilado da fonte limpa, sem caminho pessoal nas strings.

## v0.6.4 — 27/12/2026

- **Qualquer tecla**: em Modo Jogo > Tela Apagada & Automação > Teclas, cada ação ganhou o botão "Apertar tecla", que captura a tecla apertada em seguida, além da lista completa: F1 a F24, A a Z, 0 a 9, numpad, setas, Espaço, Enter, Tab, Backspace, Esc, Caps, Insert, Delete, Home, End, PageUp, PageDown, Pause, Scroll, Print, Ctrl, Shift, Alt, Win, Menu e pontuação. Vale para clicar no cursor, marcar posição, clicar na posição, clique silencioso, gatilho do macro e sequência. Conflito de tecla troca entre as ações.
- **Sequência de cliques em várias posições**: mover o cursor e apertar a tecla de marcar posição, padrão F13, em cada lugar, um depois do outro. Cada marcação entra no fim da lista, na ordem. Na tela dá para adicionar lugar, remover o último, remover em cada linha e limpar. Máximo de 50 lugares, salvos na configuração.
- **Velocidade da sequência**: presets de 50 ms a 30 s ou outro valor em milissegundos entre um clique e o próximo lugar.
- Começar e parar a sequência pelo botão ou pela tecla da sequência, padrão F14 e trocável. Clica 1, 2, 3 e volta ao 1. Botão direito ou esquerdo e clique silencioso com a tela apagada valem igual.
- API local: o status passou a trazer a sequência ativa, as posições e o próximo lugar. O POST de automação aceita ligar a sequência e definir as posições, e surgiram as ações de alternar e limpar a sequência. Marcar posição pela API também entra na sequência.

## v0.6.3 — 27/12/2026

- Início: o widget Modo Jogo virou "Mudar resolução", e o clique cicla entre Nativa, 3/4, Alta, 1/2 e 3/8. A ponte e as Configurações Rápidas saíram do Início.
- A ponte/API local mudou para Sistema & Logs > Ferramentas & Atalhos.
- Resoluções intermediárias sondadas direto no driver, mesmo sem o Windows enumerar: 2430x1620, 1872x1248, 1620x1080 e 1248x832.
- Sistema & Logs ganhou o interruptor da segunda tela virtual, para desligar e economizar memória de vídeo, bloqueado com o painel físico apagado.
- Alt+Apps principal: interruptor e botão para tornar esta a versão principal e apagar a anterior.
- Animação mais lenta e suave, 0,45 s, em menu lateral, widgets, botões e interruptores. Subtítulos cortados para uma frase curta.

## v0.6.2 — 26/12/2026

- Visual Apple HIG aplicado sobre o app existente, sem refazer nada do zero. O modelo 3D original voltou byte a byte, e widgets, ícones, API local e teclas trocáveis ficaram intactos.
- Caixas e chips sem borda, raio 10, borda só quando é aviso. Botões de 28 px, primário preenchido, secundário cinza e perigo tintado. Interruptor de sistema com sombra, widget escurece ao pressionar e animação de 0,22 s.
- Campos mortos da paleta removidos.

## v0.6.1 — 26/12/2026

- Tentativa de trazer o 3D, os widgets e os ícones de volta no estilo novo: Início com o 3D no topo, widgets rápidos logo abaixo e ícones em squircle colorido no menu lateral.
- Essa versão foi rejeitada no uso real, porque o 3D redesenhado ficou ruim. A v0.6.2 corrigiu restaurando o 3D original.

## v0.6.0 — 26/12/2026

- **Início visível**: primeira página do app e também na barra superior, mesmo com o menu lateral recolhido.
- **Todas as teclas trocáveis**: seletor para cada ação, clicar no cursor, marcar posição, clicar na posição, clique silencioso e gatilho do macro. Opções de F1 a F24, Insert, Delete, Home, End, Page Up, Page Down, Pause e Scroll Lock. Escolher tecla já usada troca as duas entre si.
- **Ponte/API local**: escuta só em `127.0.0.1`, nada na rede, com token aleatório guardado em arquivo local do app. Endpoints de saúde, estado completo, teclas disponíveis, configuração da automação e ações como marcar posição, clicar, apertar tecla, digitar texto, parar tudo, apagar e acordar a tela. Sem comando arbitrário, sem ler arquivo e sem desligar o PC.
- Card da ponte no Início e na Automação, com status, liga e desliga, copiar endereço, trocar token e parar cliques e macro.

## v0.5.1 — 26/12/2026

- Tamanho e espaçamento corrigidos, mantendo as cores da v0.5.0.
- Tipografia no padrão macOS: corpo e botão 13, secundário 11, título 17.
- Menu lateral de 208 com linhas de 28, barra superior de 52, conteúdo com largura máxima de 760 e margem de 20.
- Card agrupado com respiro de 16 por 12 e raio 10, botão com respiro de 12 por 5 e separadores espaçados.

## v0.5.0 — 26/12/2026

- **Visual novo Apple HIG**: fundo agrupado claro e preto no escuro, grupos brancos ou cinza escuro, sem borda dentro de borda.
- Interruptor verde de sistema, linha inteira clicável e um botão primário por tela.
- A tecla de marcar posição virou menu na própria linha, com o valor atual visível.
- Cor só com significado: azul para ação, verde para ligado, laranja para aviso e vermelho para erro.

## v0.4.9 — 25/12/2026

- **Tecla de marcar posição trocável**: seletor com F8, F10, F11, F12, F13, F14, F15, Insert e Pause. O padrão virou F13, que não existe no teclado físico e não abre aplicativo de captura de tela.
- Correção da causa antiga: o hook ignorava tecla injetada, então o disparo remoto nunca ativava. Com a automação ligada, as teclas de ação passaram a aceitar tecla injetada. Macro, Alt+P e Esc continuam só físicos, para o macro não se autodisparar.

## v0.4.8 — 21/12/2026

- **Macro configurável**: sequência de teclas montada na tela, com adicionar e remover tecla, e gatilho próprio.

## v0.4.6 — 21/12/2026

- Versão base registrada no histórico do projeto, já com a estrutura em três crates, core, interface e guardião, e os módulos de energia, display, GPU, bateria e automação. As versões anteriores a essa não têm registro de mudanças guardado.

## v0.2.0 — 13/11/2026

- Versão mais antiga localizada. Dela só restou o executável para Windows, guardado fora deste repositório. O código-fonte das versões entre a v0.2.0 e a v0.4.6 não foi localizado, então o histórico de código aqui começa na v0.4.6, sem versões inventadas no meio.
