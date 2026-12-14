# Sec Notes

<img src="ui/unlock-logo.png" alt="Logo do Sec Notes" width="96" height="96">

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

## Versões

| Sistema | Versão | Download |
|---|---|---|
| Omarchy / Arch Linux (x86_64) | 1.2.0 | [Release `v1.2.0`](https://github.com/jean00-bit/secnotes-omarchy/releases/tag/v1.2.0): `sec-notes-1.2.0-1-x86_64.pkg.tar.zst` |
| Windows 11 (x64) | 1.2.1 | [Release `v1.2.1-windows`](https://github.com/jean00-bit/secnotes-omarchy/releases/tag/v1.2.1-windows): `Sec.Notes_1.2.1_x64-setup.exe` |

As duas versões usam o mesmo formato de cofre e de notas: a mesma pasta abre
nos dois sistemas com a mesma senha.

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

Baixe `sec-notes-1.2.0-1-x86_64.pkg.tar.zst` da release `v1.2.0` e instale pelo
pacman:

```bash
sudo pacman -U ./sec-notes-1.2.0-1-x86_64.pkg.tar.zst
```

Outra opção é clonar o repositório e rodar `./install.sh`, que compila, instala
em `~/.local` e já grava a regra do Hyprland (`./uninstall.sh` desfaz).

Abra **Sec Notes** pelo launcher. O computador de destino precisa das
dependências instaladas pelo pacman. Rust só é necessário para compilar.

Na primeira execução, escolha uma pasta:

- **Cofre novo:** escolha uma pasta vazia e crie a senha mestra.
- **Cofre existente:** disponibilize a pasta inteira, com `cofre.json` e os
  arquivos `.note`, e digite a senha mestra original. Se a pasta for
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

Baixe `Sec.Notes_1.2.1_x64-setup.exe` da release `v1.2.1-windows`.
Se já tiver uma versão anterior, feche o Sec Notes pelo ícone perto do relógio
e instale por cima. Execute o instalador e abra **Sec Notes** no menu Iniciar. A instalação é por
usuário. Se o WebView2 estiver ausente, o instalador usa a internet para
obtê-lo.

Você pode criar um cofre vazio ou escolher a pasta de um cofre do Omarchy
com a senha mestra original. Mantenha juntos o `cofre.json` e os arquivos
`.note`. As preferências ficam em `%APPDATA%\sec-notes`.

Para desinstalar, use **Configurações → Aplicativos → Aplicativos instalados**.
A pasta escolhida para o cofre fica separada do programa.

### Tema Matte Black para o Windows

Para o Windows ficar com o visual do tema Matte Black do Omarchy (papel de parede,
modo escuro, destaque laranja, Windows Terminal e VS Code), veja
[`windows-themes/matte-black`](windows-themes/matte-black/README.md).

## Uso

- Abra **Sec Notes** pelo launcher. Se o programa já estiver aberto, o launcher
  traz a lista para frente.
- **Lista:** no topo, `+` cria uma nota, o cadeado bloqueia e `⚙` troca a
  pasta das notas. Arraste a lista pelo topo; a alça `◢` no canto muda o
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
- Ao desbloquear, só a lista abre. Cada nota abre quando você pede, ao lado da
  lista e na área de trabalho atual; notas que cairiam no mesmo lugar ficam em
  cascata.
- A nota salva sozinha cerca de 1 segundo depois que você para de digitar, e
  ao fechar.
- Quando a tela do computador bloqueia, as notas fecham e o programa pede a
  senha de novo.

## Onde ficam os dados

| O quê | Onde |
|---|---|
| Notas (criptografadas) | a pasta que você escolheu: `cofre.json` + `*.note` |
| Pasta escolhida e posições das janelas | Omarchy: `~/.config/sec-notes/local.json`; Windows: `%APPDATA%\sec-notes` (sem texto de nota) |
| Dados temporários do navegador interno | Omarchy: `$XDG_RUNTIME_DIR/sec-notes/` (na memória; apagado ao sair); Windows: pasta temporária do usuário |

O `cofre.json` guarda a chave das notas cifrada pela sua senha. Sem ele, as
notas não abrem: faça backup da pasta inteira.

## Sincronizar entre PCs (próximo passo)

Como a pasta só tem arquivos criptografados, ela pode ficar dentro de uma pasta
sincronizada com o Google Drive. Escolha a mesma pasta nos dois PCs e use a
mesma senha.

- **No segundo PC, espere a pasta terminar de sincronizar antes de abrir o
  programa.** Se ela ainda parecer vazia, o programa ofereceria criar um cofre
  novo, diferente do primeiro. Se aparecer uma cópia do cofre (por exemplo
  `cofre (1).json`), o programa avisa e não cria outro: confira a pasta.
- Recomendado: `rclone bisync`, que guarda as duas versões quando há conflito.
  `rclone mount` também funciona, com `--vfs-cache-mode writes`, mas uma nota
  aberta não se atualiza sozinha quando muda no outro PC: feche e abra de novo.
- O programa nunca sobrescreve uma versão que não leu: se a nota mudou no outro
  PC, ele grava uma cópia, e as duas aparecem na lista com a etiqueta
  "conflito". Abra as duas, junte o texto e exclua a que sobrar.
- Mas se a ferramenta de sincronização sobrescrever um arquivo sem fazer cópia,
  a edição mais antiga se perde. Isso só acontece se a mesma nota for editada
  nos dois PCs antes de sincronizar.

## Limites conhecidos

- O texto que aparece na tela pode ir para o swap. Para evitar isso, o swap do
  sistema precisa ser criptografado (configuração do sistema, não do programa).
