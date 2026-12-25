# Sec Notes 1.3.4 | Validação antes da publicação

Base: f9a966eb85d1b3c9908bf054361cc5fbf02e7acf. Use um cofre descartável.
A atualização não exige migração dos arquivos do cofre.

## Testes automatizados

- `node --test tests/preferences.test.cjs tests/sync.test.cjs` exercita a lógica da interface com
  comandos nativos simulados. Não verifica a aparência ou o sistema operacional.
- `cargo test --release --locked --lib --features tauri/custom-protocol`
  inclui compatibilidade do JSON antigo, persistência por arquivo, limites de
  tamanho e restauração em monitor à esquerda.
- Para gerar o instalador local, siga o README. No GitHub, o workflow existente
  **Sec Notes for Windows** aceita acionamento manual selecionando a branch.

## Teste nativo no Windows 11

- [ ] Instalar sobre uma cópia de teste da 1.2.1. Desbloquear e ver somente a lista.
- [ ] A partir de outro app, testar Ctrl+Alt+N, L e B. Repetir com o cofre
      bloqueado. Nenhuma nota deve ser criada nem ficar visível sem a senha.
- [ ] Desativar os atalhos, salvar e reiniciar. Reativar e conferir se uma tecla
      já reservada por outro programa gera aviso e as demais continuam funcionando.
- [ ] Abrir três notas e fixar só uma. Alternar para outro programa. Reabrir a
      nota e conferir o alfinete. Desafixar, bloquear e repetir.
- [ ] Mover e redimensionar uma nota. Fechar imediatamente, depois reabrir.
      Repetir após sair, bloquear e reiniciar. Confirmar tamanho e posição.
- [ ] Usar dois monitores com escalas diferentes, inclusive um à esquerda.
      Desconectar o segundo antes de reabrir. Confirmar que a barra fica acessível.
- [ ] Organizar em cascata, editar texto e recolher todas imediatamente. Conferir
      a última edição na lista e depois de reabrir. Não deve haver exclusões.
- [ ] Mudar fonte e opacidade, salvar e verificar nas notas já abertas e nas novas.
      Restaurar o padrão, confirmar e testar acesso à troca de pasta.
- [ ] Confirmar que a bandeja e o comportamento no Alt+Tab não regrediram.

No Omarchy repetir a movimentação, fixação, mudança de área de trabalho e
os comandos de segunda instância. A integração de janelas requer Hyprland.

## Bloqueio no Omarchy com Hyprland

- [ ] Ativar a restauração de posições, deixar a lista na área 2 e uma nota
      na área 3. Bloquear a tela na área 5 e desbloquear o cofre.
- [ ] Conferir que a lista voltou à área 2. Reabrir a nota e conferir que
      ela voltou à área 3, mesmo se a área ficou vazia durante o bloqueio.
- [ ] Repetir com a restauração desativada e conferir que as janelas abrem
      na área atual. Testar também uma nota fixada e um monitor desconectado.

## Fora desta entrega

Busca excluída por solicitação. Continuam pendentes a alteração da senha,
o bloqueio por inatividade e por evento de sessão, backups automáticos,
lixeira, histórico, etiquetas, sincronização integrada, melhorias na resolução
de conflitos e otimizações de desempenho. A publicação depende de validação.
