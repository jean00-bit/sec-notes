# Sec Notes 1.3.1 — sincronização
- Testes Rust: 92 executados com sucesso, 1 ignorado (gerador de fixture).
- Testes JavaScript: 11 executados com sucesso, incluindo atualização remota, identidade estável e remoção de conteúdo da tela.
- Gerados binários x64 para Windows (GNU/NSIS) e Linux; verificado conteúdo do instalador e pacote.
- Testes em dois diretórios simulam a transferência sequencial de arquivos, renomeações, relógios divergentes e exclusões.
- Pendente: validação na sessão real de Windows e na sessão Omarchy/Hyprland, com o sincronizador escolhido pelo usuário.
- Atualizar as duas máquinas e aguardar o término da sincronização antes de alternar entre elas. Testar primeiro em cofre descartável.
- A exclusão é definitiva no aplicativo. O marcador criptografado guarda apenas o ID; o aplicativo apaga cópias legíveis da nota na pasta. Lixeiras e backups externos não são controlados pelo Sec Notes.
