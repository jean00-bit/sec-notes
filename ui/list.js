// List window: every note as an editable card, newest first. Each card has its own editor
// (editor.js). Cards are kept alive across refreshes; a card being edited is never rebuilt.
(() => {
  'use strict';
  const { invoke } = window.__TAURI__.core;
  const { listen, emit } = window.__TAURI__.event;
  const janela = window.__TAURI__.window.getCurrentWindow();
  const $ = (id) => document.getElementById(id);
  const { criarEditor, criarMarcador, comLimite } = window.NotasEditor;
  const LIMITE_FECHAR_MS = 3000;

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const cartoes = [];          // card objects, in DOM order
  let ultimo = { notas: [], ilegiveis: 0, pasta_indisponivel: false };
  let recarregando = false;
  let deNovo = false;
  let primeiraLeitura = true;
  const porElemento = new WeakMap();
  const visibilidade = new IntersectionObserver((entradas) => {
    for (const entrada of entradas) {
      const card = porElemento.get(entrada.target);
      if (!card) continue;
      card.visivel = entrada.isIntersecting;
      if (card.visivel) atualizarCorpo(card);
    }
  }, { root: $('notas') });

  function atualizarCorpo(card) {
    if (!card.visivel || document.activeElement === card.corpo ||
        card.ed.dirty || card.ed.hash === card.hash) return;
    if (card.ed.aplicar(card.snapshot)) {
      card.marcador.setHabilitado(!card.aberta && card.ed.carregada);
      card.atualizarVazio();
    }
  }

  function removerCartao(card) {
    visibilidade.unobserve(card.el);
    porElemento.delete(card.el);
    card.visivel = false;
    card.ed.destruir();
    card.el.remove();
  }

  const dois = (n) => String(n).padStart(2, '0');
  function data(ms) {
    const d = new Date(ms);
    return `${dois(d.getDate())}/${dois(d.getMonth() + 1)}/${d.getFullYear()} ${dois(d.getHours())}:${dois(d.getMinutes())}`;
  }

  function erroGeral(msg) {
    $('erro').hidden = !msg;
    $('erro').textContent = msg || '';
  }

  function el(tag, cls, texto) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (texto !== undefined) e.textContent = texto;
    return e;
  }

  function botao(cls, texto, titulo) {
    const b = el('button', cls, texto);
    b.type = 'button';
    b.title = titulo;
    return b;
  }

  // Inline SVG trash icon (no emoji font assumed).
  function iconeLixeira() {
    const svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', '13');
    svg.setAttribute('height', '13');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    for (const d of ['M3 6h18', 'M8 6V4h8v2', 'M6 6l1 14h10l1-14']) {
      const p = document.createElementNS(SVG_NS, 'path');
      p.setAttribute('d', d);
      svg.appendChild(p);
    }
    return svg;
  }

  async function abrirNota(card) {
    try {
      // Flush the card's own edits first, so the floating note opens with the latest text.
      const err = await card.ed.salvar();
      if (err) return;
      await invoke('abrir_nota', { file: card.ed.file });
    } catch (e) {
      card.setAviso(String(e));
    }
    recarregar();
  }

  function criarCartao(n) {
    const corpo = el('div', 'corpo');
    corpo.contentEditable = 'false';
    corpo.spellcheck = false;
    corpo.dataset.vazio = 'Nota vazia';

    const aviso = el('p', 'aviso-cartao');
    aviso.hidden = true;

    const confirmar = el('div', 'confirmar');
    confirmar.hidden = true;
    confirmar.appendChild(el('span', null, 'Excluir permanentemente? Não há recuperação.'));
    const sim = botao('btn-perigo', 'Excluir', 'Excluir esta nota');
    const nao = botao('btn-claro', 'Cancelar', 'Cancelar');
    confirmar.append(sim, nao);

    // A read-only (aberta) card cannot change color: its save would carry a stale base.
    const marcador = criarMarcador({ onEscolher: (c) => { if (!card.aberta) card.ed.definirCor(c); } });
    marcador.setHabilitado(false);
    const data_ = el('span', 'data');
    const tag = el('span', 'tag', 'aberta');
    tag.hidden = true;
    const abrir = botao('acao', '↗', 'Soltar na tela');
    const lixo = botao('acao', '', 'Excluir');
    lixo.appendChild(iconeLixeira());

    const topo = el('div', 'topo');
    topo.append(marcador.el, data_, tag);
    const rodape = el('div', 'rodape');
    rodape.append(abrir, lixo);
    topo.appendChild(rodape);

    const c = el('article', 'card');
    c.append(topo, corpo, aviso, confirmar);

    const card = {
      el: c,
      corpo,
      marcador,
      data: data_,
      tag,
      aberta: !!n.aberta,
      visivel: false,
      hash: n.hash,
      snapshot: n,
      ed: null,
      setAviso(msg) {
        aviso.hidden = !msg;
        aviso.textContent = msg || '';
      },
      atualizarVazio() {
        corpo.classList.toggle('vazio', !corpo.textContent.trim());
      },
    };

    card.ed = criarEditor({
      el: corpo,
      file: n.file,
      id: n.id,
      cor: n.cor,
      editavel: !n.aberta,
      focarAoCarregar: false,
      onCor: (cor) => marcador.setCor(cor),
      onSalvo: () => card.setAviso(''),
      onExcluida: () => recarregar(),
      onErro: (msg) => card.setAviso(msg),
    });
    marcador.setCor(n.cor);
    porElemento.set(c, card);
    visibilidade.observe(c);

    corpo.addEventListener('input', () => card.atualizarVazio());
    corpo.addEventListener('blur', () => {
      card.atualizarVazio();
      atualizarCorpo(card); // pick up changes made while this card had focus
    });
    // Ctrl+B / Ctrl+I / Ctrl+U, as in the floating note.
    const atalhos = { b: 'bold', i: 'italic', u: 'underline' };
    corpo.addEventListener('keydown', (ev) => {
      const cmd = atalhos[ev.key.toLowerCase()];
      if (!(ev.ctrlKey || ev.metaKey) || ev.altKey || !cmd) return;
      ev.preventDefault();
      document.execCommand(cmd, false, null);
      card.ed.marcar();
    });

    // Clicking an open note's card brings the floating note forward; no edit here.
    c.addEventListener('click', (ev) => {
      if (ev.target.closest('button, .marcador-wrap, .confirmar')) return;
      if (card.aberta) abrirNota(card);
    });

    abrir.addEventListener('click', (ev) => {
      ev.stopPropagation();
      abrirNota(card);
    });

    lixo.addEventListener('click', () => {
      card.setAviso('');
      confirmar.hidden = false;
      nao.focus();
    });
    nao.addEventListener('click', () => { confirmar.hidden = true; });
    sim.addEventListener('click', async () => {
      // Save first: if the save fails the text stays on screen and the delete is not sent.
      const err = await card.ed.salvar();
      if (err) {
        card.setAviso(err);
        return;
      }
      try {
        await invoke('excluir_nota', { file: card.ed.file });
        removerCartao(card);
        const i = cartoes.indexOf(card);
        if (i >= 0) cartoes.splice(i, 1);
      } catch (e) {
        // Usually "alterada em outro PC": the reload below refreshes the hash, so the user
        // sees the newer text and can confirm again.
        confirmar.hidden = true;
        card.setAviso(String(e));
      }
      recarregar();
    });

    return card;
  }

  function atualizarCartao(card, n) {
    card.hash = n.hash;
    card.snapshot = n;
    if (!card.ed.carregada) {
      card.corpo.textContent = n.preview;
      card.marcador.setCor(n.cor);
      card.atualizarVazio();
    }
    card.data.textContent = data(n.editada_em);
    card.tag.hidden = !n.aberta;
    card.el.classList.toggle('aberta', !!n.aberta);
    if (n.aberta !== card.aberta) {
      card.aberta = !!n.aberta;
      if (card.aberta && card.ed.dirty) card.ed.salvar(); // flush before going read-only
      card.ed.setEditavel(!card.aberta);
      card.marcador.setHabilitado(!card.aberta && card.ed.carregada);
    }
    atualizarCorpo(card);
  }

  // Keeps existing cards in place while one is being edited; a new card goes before the next
  // card of the list. When nothing is being edited, the whole order is re-applied.
  function ordenar(lista) {
    const box = $('notas');
    const editando = cartoes.some((c) => c.ed.dirty || c.corpo.contains(document.activeElement));
    for (let i = lista.length - 1; i >= 0; i--) {
      const c = lista[i];
      if (c.el.parentNode !== box) box.insertBefore(c.el, i + 1 < lista.length ? lista[i + 1].el : null);
    }
    if (!editando) {
      lista.forEach((c, i) => {
        if (box.children[i] !== c.el) box.insertBefore(c.el, box.children[i] || null);
      });
    }
  }

  function render(lista) {
    ultimo = lista;
    if (lista.pasta_indisponivel) {
      $('indisponivel').hidden = false;
      return;
    }
    window.NotasPreferencias.contagem(lista.notas.filter((n) => n.aberta).length);
    const porArquivo = new Map(cartoes.map((c) => [c.ed.file, c]));
    const noLista = new Set(lista.notas.map((n) => n.file));
    for (let i = cartoes.length - 1; i >= 0; i--) {
      const c = cartoes[i];
      // A card with edits of its own stays until they are saved.
      if (!noLista.has(c.ed.file) && !c.ed.dirty) {
        removerCartao(c);
        cartoes.splice(i, 1);
      }
    }
    const ordem = [];
    for (const n of lista.notas) {
      let card = porArquivo.get(n.file);
      if (!card) {
        card = criarCartao(n);
        cartoes.push(card);
      }
      atualizarCartao(card, n);
      ordem.push(card);
    }
    ordenar(ordem);

    const vazio = lista.notas.length === 0 && !lista.pasta_indisponivel;
    $('vazio').hidden = !vazio;
    $('ilegiveis').hidden = !lista.ilegiveis;
    $('ilegiveis').textContent = `${lista.ilegiveis} arquivo(s) não puderam ser lidos`;
    $('indisponivel').hidden = !lista.pasta_indisponivel;
  }

  // Serialized: a reload requested while one runs is done once more afterwards.
  async function recarregar() {
    if (recarregando) {
      deNovo = true;
      return;
    }
    recarregando = true;
    try {
      do {
        deNovo = false;
        try {
          render(await invoke('listar'));
          erroGeral('');
        } catch (e) {
          if (String(e) !== 'Bloqueado') erroGeral(String(e));
        }
      } while (deNovo);
    } finally {
      recarregando = false;
      primeiraLeitura = false;
    }
  }

  $('b-nova').addEventListener('click', () => {
    invoke('nova_nota').then(() => recarregar()).catch((e) => erroGeral(String(e)));
  });
  $('b-bloquear').addEventListener('click', () => {
    invoke('bloquear').catch((e) => erroGeral(String(e)));
  });
  listen('erro-atalho', ({ payload }) => erroGeral(String(payload)));
  $('b-trocar').addEventListener('click', async () => {
    try {
      // A different folder locks the app (this window closes); the same one changes nothing.
      await invoke('escolher_pasta');
      window.NotasPreferencias.fechar();
    } catch (e) {
      erroGeral(String(e));
    }
  });

  // Resize from the bottom-right corner, as in the floating note.
  $('alca').addEventListener('mousedown', (ev) => {
    ev.preventDefault();
    janela.startResizeDragging('SouthEast').catch(() => {});
  });

  // Lock: flush every dirty card, then answer so the backend can close this window.
  listen('salvar-agora', async () => {
    await Promise.all(cartoes.map((c) => c.ed.salvar()));
    await emit('salvo', { label: janela.label });
  });

  // Closing the list (Super+W, compositor) saves the dirty cards first. If a save fails the
  // window stays open once, so the text is not lost silently; a second close discards.
  let falhouAoFechar = false;
  janela.onCloseRequested(async (ev) => {
    const salvos = Promise.all(cartoes.map((c) => c.ed.salvar())).then((rs) => rs.filter(Boolean));
    const erros = await comLimite(salvos, LIMITE_FECHAR_MS, ['Tempo esgotado ao salvar.']);
    if (!erros.length) {
      falhouAoFechar = false;
      return;
    }
    if (!falhouAoFechar) {
      falhouAoFechar = true;
      ev.preventDefault();
      erroGeral(erros[0] + ' Feche de novo para descartar.');
    }
  }).catch(() => {});

  listen('notas-mudaram', recarregar);
  // Note windows opening or closing change the "aberta" flags; the backend says so.
  listen('janelas-mudaram', recarregar);
  janela.onFocusChanged(({ payload }) => { if (payload && !primeiraLeitura) recarregar(); }).catch(() => {});

  recarregar();
})();
