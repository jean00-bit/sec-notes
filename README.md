# Sec Notes – Notas seguras

<img src="docs/icone-sn.png" alt="Ícone SN do Sec Notes" width="128" height="128">

Notas adesivas (post-its) para o Omarchy e o Windows 11, com o texto
criptografado no disco. As janelas são translúcidas e leves. No Omarchy, o
visual segue o tema atual (e muda junto quando você troca de tema); no Windows,
segue o modo claro ou escuro do sistema. Cada nota tem um marcador ● de cor viva
(vermelho, amarelo, verde ou azul) e formatação simples: negrito, itálico,
sublinhado, riscado e lista.

- As notas ficam numa pasta escolhida por você, como arquivos `.note`
  criptografados (XChaCha20-Poly1305). A senha passa pelo Argon2id e nunca é
  gravada em lugar nenhum.
- O programa não usa a internet.
- Quando a tela do computador bloqueia, as notas fecham e o programa pede a
  senha de novo. O botão "Bloquear" na lista faz o mesmo.

> **Se você esquecer a senha, as notas não têm recuperação.** Não existe senha
> mestra nem "esqueci minha senha".

## Por que o Sec Notes existe

O Sec Notes nasceu da vontade de ter um app de notas que funcionasse tanto no
Omarchy (Linux) quanto no Windows, com as mesmas notas nos dois, sem depender da
nuvem de uma empresa. E que fosse criptografado e seguro.

Por isso:

- **Conversa com os dois sistemas:** a mesma pasta de notas abre no Omarchy e no
  Windows, com a mesma senha.
- **Sem nuvem do app:** não há conta, servidor nem serviço do Sec Notes. As
  notas ficam numa pasta sua, no seu computador.
- **Criptografado:** o texto das notas é cifrado antes de ser gravado no disco, e
  só a sua senha abre o cofre.
- **Sincronizar é escolha sua:** para usar as notas em dois computadores, você
  decide como levar a pasta de um para o outro. Se usar um serviço como o Google
  Drive, ele guarda apenas os arquivos criptografados, sem acesso ao texto.

## Versões

O código desta árvore corresponde à **1.3.4**. No Omarchy, o Sec Notes agora
lembra a área de trabalho da lista e das notas abertas antes do bloqueio.
A correção respeita a opção de restaurar posições e mantém o formato do cofre.

Consulte as [releases](https://github.com/jean00-bit/sec-notes/releases) para ver os pacotes disponíveis.

### Downloads da versão 1.3.4

| Sistema | Versão | Download |
|---|---|---|
| Omarchy / Arch Linux (x86_64) | 1.3.4 | [Release `v1.3.4`](https://github.com/jean00-bit/sec-notes/releases/tag/v1.3.4): `Sec-Notes-1.3.4-Omarchy-x64.zip` |
| Windows 11 (x64) | 1.3.4 | [Release `v1.3.4-windows`](https://github.com/jean00-bit/sec-notes/releases/tag/v1.3.4-windows): `Sec.Notes_1.3.4_x64-setup.exe` |

As duas versões usam o mesmo formato de cofre e de notas: a mesma pasta abre
nos dois sistemas com a mesma senha.

**Novidades da 1.3:** novo ícone SN, alfinete para manter a nota por cima,
configurações de letra e opacidade, atalhos de teclado, organização das janelas
e sincronização sem notas repetidas. A lista completa está nas páginas das
releases.

> **Antes de atualizar da 1.2 ou anterior:** resolva as notas com a etiqueta
> "conflito" e atualize todos os computadores que usam o mesmo cofre. A partir da 1.3.2, o app
> mostra só a cópia mais recente e apaga a outra ao editar ou excluir a nota.

Os arquivos automáticos de código-fonte das tags históricas `v1.3.2` e
`v1.3.2-windows` correspondem à 1.2.1. Para compilar a série 1.3, use
a tag `v1.3.4` ou a revisão atual.

**Novidades da 1.2.1 (só Windows):**

- O app não mostra mais um botão na barra de tarefas: fica só no ícone perto
  do relógio. As janelas também não aparecem no Alt+Tab.

**Novidades da 1.2.0:**

- Janelas translúcidas e visual mais leve.
- Ao desbloquear, abre só a lista. Cada nota abre quando você pede, ao lado da
  lista e na área de trabalho atual.
- Notas que abririam no mesmo lugar ficam em cascata, sem se sobrepor (Omarchy).
- Mais rápido: o tema já é aplicado quando a janela abre, a pasta de notas é
  lida em paralelo e as janelas abrem mais rápido.
- Windows: a lista e as notas abrem no tamanho certo, sem ocupar a tela inteira.

## Instalar no Omarchy / Arch Linux

Baixe `Sec-Notes-1.3.4-Omarchy-x64.zip` da release `v1.3.4`, extraia, abra um
terminal na pasta extraída e instale pelo pacman:

```bash
sha256sum -c SHA256SUMS.txt
sudo pacman -U ./sec-notes-1.3.4-1-x86_64.pkg.tar.zst
```

Outra opção é clonar o repositório e rodar `./install.sh`, que compila a 1.3.4, instala
em `~/.local` e já grava a regra do Hyprland (`./uninstall.sh` desfaz).

Abra **Sec Notes** pelo launcher. O computador de destino precisa das
dependências instaladas pelo pacman. Rust só é necessário para compilar.

Na primeira execução, escolha uma pasta:

- **Cofre novo:** escolha uma pasta vazia e crie a senha mestra.
- **Cofre existente:** disponibilize a pasta inteira, com `cofre.json` e os
  arquivos `.note` e `.deleted` existentes, e digite a senha mestra original. Se a pasta for
  sincronizada, espere a sincronização terminar antes de escolhê-la.

O pacote contém o programa, os ícones e a entrada do launcher. A seleção da
pasta ocorre no aplicativo. Para janelas flutuantes no Omarchy, copie a
regra de `/usr/share/doc/sec-notes/hyprland.lua` para seu
`~/.config/hypr/bindings.lua` e confira com `hyprctl reload` e
`hyprctl configerrors`. Se já houver um bloco `sec-notes`, substitua esse bloco.

**Desinstalar:** execute `sudo pacman -R sec-notes`. O cofre e as
preferências do usuário ficam disponíveis para uma reinstalação.

### Compilar e empacotar

Na raiz do repositório, rode `makepkg --syncdeps`. Para compilar sem
empacotar, rode `cargo build --release --locked --bin sec-notes --features
tauri/custom-protocol`.

Se o app foi instalado anteriormente com `./install.sh`, feche o programa e
rode `./uninstall.sh` antes de instalar o pacote. Isso evita que
`~/.local/bin/sec-notes` tenha prioridade sobre a versão do pacman e preserva
seu cofre e a pasta selecionada. Para persistir a regra flutuante, siga o
passo do Hyprland acima após a migração.

## Instalar no Windows 11 (x64)

Baixe `Sec.Notes_1.3.4_x64-setup.exe` da release `v1.3.4-windows`.
Se já tiver uma versão anterior, feche o Sec Notes pelo ícone perto do relógio
e instale por cima. Execute o instalador e abra **Sec Notes** no menu Iniciar. A instalação é por
usuário. Se o WebView2 estiver ausente, o instalador usa a internet para
obtê-lo.

Você pode criar um cofre vazio ou escolher a pasta de um cofre do Omarchy
com a senha mestra original. Mantenha juntos o `cofre.json` e os arquivos
`.note` e `.deleted`. As preferências ficam em `%APPDATA%\sec-notes`.

Para desinstalar, use **Configurações → Aplicativos → Aplicativos instalados**.
A pasta escolhida para o cofre fica separada do programa.

### Compilar no Windows

Instale Rust stable MSVC x64, Visual Studio Build Tools com C++ e Windows SDK, Node.js LTS com npm e o WebView2. Na raiz do projeto, execute `Compilar-Windows.cmd`. O script executa os testes e gera o instalador NSIS. Consulte o [roteiro de validação](docs/validacao-1.3.md).

## Uso

- Abra **Sec Notes** pelo launcher. Se o programa já estiver aberto, o launcher
  traz a lista para frente.
- **Lista:** no topo, `+` cria uma nota, o cadeado bloqueia e `⚙` abre as configurações, onde você pode trocar a pasta das notas. Arraste a lista pelo topo; a alça `◢` no canto muda o
  tamanho. Dá para escrever direto nos cartões da lista.
- **Cartão:** o marcador ● mostra a cor; clique nele para trocar. `↗` solta a
  nota na tela como janela flutuante; enquanto ela estiver solta, o cartão
  fica marcado "aberta" e só para leitura. A lixeira exclui (pede
  confirmação; se a nota mudou em outro PC, nada é excluído).
- **Nota solta:** arraste pela barra de cima; para mudar o tamanho, use a alça
  `◢` ou Super + botão direito do mouse. Na barra: ● troca a cor, `+` cria
  outra nota e `☰` abre a lista. Para fechar, use o fechamento da janela do
  sistema: no Omarchy, Super+W ou o × da barra de título; no Windows, o × da
  janela.
- O alfinete fixa a nota. Nas configurações, ajuste a fonte, a opacidade, os atalhos e a restauração da posição. O botão de janelas organiza ou recolhe as notas abertas.
- Use Ctrl+Alt+N para criar, Ctrl+Alt+L para abrir a lista e Ctrl+Alt+B para bloquear. No Windows os atalhos podem ser globais. No Omarchy funcionam com o app em foco. Para usá-los globalmente, associe no Hyprland os comandos `sec-notes --nova`, `sec-notes` e `sec-notes --bloquear` com o aplicativo em execução.
- Ao desbloquear, só a lista abre. No Omarchy, com a restauração de posição
  ativada, ela volta à área de trabalho onde estava antes do bloqueio.
  As notas que estavam abertas também voltam às suas áreas na primeira vez
  que você as reabre. As notas fixadas continuam na área ativa do monitor.
- A nota salva sozinha cerca de 1 segundo depois que você para de digitar, e
  ao fechar.
- Quando a tela do computador bloqueia, as notas fecham e o programa pede a
  senha de novo.

## Onde ficam os dados

| O quê | Onde |
|---|---|
| Notas (criptografadas) | a pasta que você escolheu: `cofre.json` + `*.note` + marcadores `*.deleted` |
| Pasta escolhida e posições das janelas | Omarchy: `~/.config/sec-notes/local.json`; Windows: `%APPDATA%\sec-notes` (sem texto de nota) |
| Dados temporários do navegador interno | Omarchy: `$XDG_RUNTIME_DIR/sec-notes/` (na memória; apagado ao sair); Windows: pasta temporária do usuário |

O `cofre.json` guarda a chave das notas cifrada pela sua senha. Sem ele, as
notas não abrem: faça backup da pasta inteira.

## Sincronizar entre PCs (1.3.1 ou posterior)

Use a mesma pasta criptografada, com o mesmo `cofre.json` e senha, nos dois
computadores. O Sec Notes continua sem acessar a internet: Google Drive, rclone
ou outro sincronizador é responsável por levar os arquivos entre as máquinas.

- Atualize **ambos** os computadores para a 1.3.1 ou posterior antes de voltar a sincronizar.
  Os cofres e notas existentes continuam legíveis e não precisam ser recriados.
- Espere a sincronização terminar antes de abrir o programa no segundo PC e
  antes de trocar de computador. Nunca crie um novo cofre numa pasta ainda vazia
  por atraso da sincronização.
- Cada nota tem um ID permanente. A lista consolida arquivos com o mesmo ID
  mesmo quando o sincronizador os renomeia. A versão mais recente é lida; ao
  salvar, o Sec Notes grava no nome estável e remove os aliases antigos que
  conseguiu autenticar e que não mudaram.
- A lista e as notas abertas se atualizam por eventos da pasta, ao focar a
  janela e também periodicamente (até 15 segundos, além do tempo do sincronizador).
- Não há mais cópia de conflito gerada pelo Sec Notes. Considerando uso de
  um computador por vez, a edição atual atualiza a mesma nota; não há mesclagem
  de edições simultâneas. Evite editar em dois computadores sem sincronizar.
- **Exclusão definitiva no aplicativo:** o Sec Notes mantém um marcador
  autenticado `<id>.deleted` contendo somente o ID criptografado, sem texto ou
  cor, e remove os arquivos legíveis da nota. Se uma cópia antiga voltar a
  aparecer no cofre, será ocultada e removida. Mantenha os marcadores sincronizados;
  não os apague. O aplicativo não tem lixeira nem restauração de notas.
- O serviço de sincronização, o sistema de arquivos, backups ou a lixeira da
  nuvem podem conservar cópias externas. O Sec Notes não consegue apagá-las nem
  garantir eliminação forense do armazenamento.

## Limites conhecidos

- O texto que aparece na tela pode ir para o swap. Para evitar isso, o swap do
  sistema precisa ser criptografado (configuração do sistema, não do programa).
