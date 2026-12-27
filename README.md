# SurfaceApp — ferramenta de otimização e automação para Microsoft Surface no Windows

Painel de controle, otimização e automação para notebook Microsoft Surface com Windows, escrito em Rust puro e compatível com todos os Surface Books da Microsoft, 1, 2 e 3, em todos os tamanhos de tela, 13,5 e 15 polegadas. Um executável leve, sem Electron e sem WebView, com interface no estilo das Human Interface Guidelines da Apple, modo claro e escuro. Reúne macro de cliques, automação com qualquer tecla, tela apagada com a sessão desbloqueada, perfis de energia e economia de bateria num lugar só.

Versão atual: **v0.6.5**. Histórico completo em [CHANGELOG.md](CHANGELOG.md).

## Baixar o programa (.exe)

O executável pronto para baixar fica na página de releases do repositório: [github.com/Nanyakii/SurfaceApp/releases](https://github.com/Nanyakii/SurfaceApp/releases). Baixe o zip da versão mais nova, extraia e abra `surfaceapp.exe`. Se a release ainda não estiver publicada, o zip pronto é gerado a partir deste código com o `build.bat` abaixo.

## Compatibilidade

- **Todos os Surface Books da Microsoft**: Surface Book 1, Surface Book 2 e Surface Book 3, nos tamanhos 13,5" (3000×2000) e 15" (3240×2160). As resoluções oferecidas vêm sempre dos modos reais que o driver da sua tela aceita, então funciona em qualquer tamanho.
- **Windows 11 é o preferencial**: nele funciona tudo, do Windows 10 e do 11.
- **Windows 10**: funciona, mas recurso que só existe no Windows 11 não aparece nem tenta funcionar. Em Sistema & Logs fica o aviso "Somente Windows 11" explicando.
- **Linux e outros sistemas**: o download continua disponível aqui, mas o programa só funciona no Windows. O zip traz `surfaceapp-linux.sh`, que reconhece o sistema e avisa isso sem fingir que roda.
- Continua leve: Rust puro, sem Electron, sem WebView, executável único otimizado para tamanho.

## O que ele faz

- **Início**: modelo 3D do notebook, widgets rápidos e atalhos de resolução, energia e automação.
- **Modo Jogo**: perfis de desempenho, troca de resolução em um clique, tela física apagada com a sessão desbloqueada e automação de cliques.
- **Automação de cliques**: clique no cursor, clique em posição marcada e sequência de cliques em vários lugares, um depois do outro, com velocidade configurável de 50 ms a 30 s. Até 50 lugares salvos.
- **Qualquer tecla**: cada ação pode ser disparada pela tecla que você quiser, capturada ao apertar, ou escolhida numa lista completa com F1 a F24, letras, números, numpad, setas e modificadores. Se duas ações usarem a mesma tecla, elas trocam entre si.
- **Macro configurável**: sequência de teclas com gatilho trocável, adicionar e remover teclas na tela.
- **API local para qualquer IA**: ponte HTTP só em `127.0.0.1`, protegida por token, para consultar estado e disparar ações de automação sem tecla física nem sintética. Sem comando arbitrário e sem acesso à rede.
- **Energia e sistema**: planos de energia, preferências de GPU por aplicativo, bateria, segunda tela virtual e ferramentas do Windows num lugar só.
- **Guardião**: processo companheiro que mantém o app principal de pé e cuida da instalação como principal.

## Como usar

1. Extraia o zip da versão e abra `surfaceapp.exe`.
2. Clique em **Instalar** e aceite o administrador. Ele fecha a versão atual e instala como principal.
3. `Alt+Apps` abre ou traz o SurfaceApp para frente. `Alt+P` minimiza e restaura.
4. Em **Modo Jogo > Tela Apagada & Automação**, marque posições com a tecla de marcar, padrão `F13`, e rode a sequência com a tecla da sequência, padrão `F14`. As duas são trocáveis.

## Imagens

![Início claro](docs/imagens/inicio-claro.png)

![Início escuro](docs/imagens/inicio-escuro.png)

![Automação claro](docs/imagens/automacao-claro.png)

![Automação escuro](docs/imagens/automacao-escuro.png)

Prévias desenhadas das telas, rotuladas como prévias. Print real fica em `docs/imagens/print-real-modo-jogo-v0.6.4.png` quando publicado.

## Compilar

Requer Rust com o alvo `x86_64-pc-windows-gnu` e MinGW para o recurso de ícone.

```bat
build.bat
```

O script compila o app e o guardião em release, com otimização de tamanho, LTO e símbolos removidos.

Observação: o ícone `assets/app.ico` de cada crate não está neste repositório ainda. Para compilar, coloque um `.ico` nesse caminho em `crates/gui` e `crates/guardian`, ou remova a linha do ícone de `app.rc`.

## Estrutura

- `crates/core`: lógica do sistema, automação, energia, display, GPU, instalação e API local, com testes.
- `crates/gui`: interface em egui/eframe, tema claro e escuro e o modelo 3D.
- `crates/guardian`: processo guardião.

## Versões

Um commit por versão, da v0.4.6 até a v0.6.5, cada um descrevendo o que a versão adicionou. A v0.2.0 é a mais antiga localizada, só restou o executável dela fora deste repositório, e o código entre a v0.2.0 e a v0.4.6 não foi localizado. Detalhe de cada versão em [CHANGELOG.md](CHANGELOG.md).

## Licença

Projeto pessoal, publicado para portfólio. Ainda sem licença definida, não é MIT nem outra licença por enquanto.

## Palavras-chave

Surface, Surface Book, Surface Book 1, Surface Book 2, Surface Book 3, Surface Hub, Microsoft, Windows, notebook Microsoft, ferramenta de otimização para Surface, automação, macro, tela apagada, economia de bateria, Rust.
