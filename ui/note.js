// Note window: a contenteditable sticky note that saves itself. The editing logic lives in
// editor.js (shared with the list cards); this file wires the window's buttons and events.
(() => {
  'use strict';
  const { invoke } = window.__TAURI__.core;
  const { listen, emit } = window.__TAURI__.event;
  const janela = window.__TAURI__.window.getCurrentWindow();
  const $ = (id) => document.getElementById(id);
  const { criarEditor, criarMarcador, comLimite } = window.NotasEditor;
  const LIMITE_FECHAR_MS = 3000;

  const params = new URLSearchParams(location.search);
  const file = params.get('file');
  const id = params.get('id');
  let falhouAoFechar = false;

  function faixa(msg) {
    $('faixa').hidden = !msg;
    $('faixa').textContent = msg || '';
  }

  const marcador = criarMarcador({ onEscolher: (c) => ed.definirCor(c) });
  $('barra-marcador').appendChild(marcador.el);

  const ed = criarEditor({
    el: $('editor'),
    file,
    id,
    cor: 'amarelo',
    focarAoCarregar: true,
    onCor: (c) => marcador.setCor(c),
    onSalvo: () => faixa(''),
    onExcluida: () => { faixa('Nota excluída'); janela.close().catch(() => {}); },
    onErro: (msg) => faixa(msg),
  });
  marcador.setCor(ed.cor);

  const editor = $('editor');
  let ultimaSelecao = null;

  // Remember the editor's last selection, so a toolbar button reached with the keyboard
  // (focus leaves the editor) still formats the text that was selected.
  document.addEventListener('selectionchange', () => {
    const s = window.getSelection();
    if (s.rangeCount && editor.contains(s.anchorNode)) ultimaSelecao = s.getRangeAt(0).cloneRange();
  });
  function focarComSelecao() {
    if (document.activeElement === editor) return;
    editor.focus();
    if (ultimaSelecao) {
      const s = window.getSelection();
      s.removeAllRanges();
      s.addRange(ultimaSelecao);
    }
  }

  for (const b of document.querySelectorAll('.barra-baixo [data-cmd]')) {
    b.addEventListener('mousedown', (ev) => ev.preventDefault()); // keep the selection
    b.addEventListener('click', () => {
      focarComSelecao();
      document.execCommand(b.dataset.cmd, false, null);
      ed.marcar();
    });
  }

  $('b-nova').addEventListener('click', () => invoke('nova_nota').catch((e) => faixa(String(e))));
  $('b-lista').addEventListener('click', () => invoke('abrir_lista').catch((e) => faixa(String(e))));
  $('alca').addEventListener('mousedown', (ev) => {
    ev.preventDefault();
    janela.startResizeDragging('SouthEast').catch(() => {});
  });

  // On a system close request, save first. If the save fails, keep the window open once
  // so the text is not lost silently; a second close discards.
  janela.onCloseRequested(async (ev) => {
    const posicao = comLimite(invoke('guardar_posicao').catch(() => {}), 800, null);
    const err = await comLimite(ed.salvar(), LIMITE_FECHAR_MS, 'Tempo esgotado ao salvar.');
    await posicao;
    if (!err || err === 'Bloqueado') {
      falhouAoFechar = false;
      return;
    }
    if (!falhouAoFechar) {
      falhouAoFechar = true;
      ev.preventDefault();
      faixa(err + ' Feche de novo para descartar.');
    }
  });

  // Lock: the backend asks every note to save now and waits for one "salvo" per window.
  listen('salvar-agora', async () => {
    await ed.salvar();
    await emit('salvo', { label: janela.label });
  });

  listen('notas-mudaram', () => ed.recarregar());
  janela.onFocusChanged(({ payload }) => { if (payload) ed.recarregar(); }).catch(() => {});

  if (file && id) ed.iniciar().then((ok) => { if (ok) faixa(''); });
  else faixa('Nota inválida');
})();
