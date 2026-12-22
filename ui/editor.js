// Shared note editor: the floating note and every list card use criarEditor(). It loads
// the note, saves it with its base hash, using its permanent ID.
// Also criarMarcador(): the colored dot with its inline color popover.
(() => {
  'use strict';
  const { invoke } = window.__TAURI__.core;

  const CORES = ['verde', 'amarelo', 'vermelho', 'azul'];
  const NOMES = { verde: 'Verde', amarelo: 'Amarelo', vermelho: 'Vermelho', azul: 'Azul' };
  const DEBOUNCE_MS = 1000;

  // WebKit writes <strike> for strikeThrough (and may write strong/em); the backend only
  // keeps b, i, u, s, ul, li, br, div, p. Map them before saving so nothing is lost.
  function htmlParaSalvar(editor) {
    const copia = editor.cloneNode(true);
    const troca = { STRIKE: 's', DEL: 's', STRONG: 'b', EM: 'i' };
    for (const velho of copia.querySelectorAll('strike, del, strong, em')) {
      const novo = document.createElement(troca[velho.tagName]);
      while (velho.firstChild) novo.appendChild(velho.firstChild);
      velho.replaceWith(novo);
    }
    return copia.innerHTML;
  }

  function cursorNoFim(editor) {
    editor.focus();
    const r = document.createRange();
    r.selectNodeContents(editor);
    r.collapse(false);
    const s = window.getSelection();
    s.removeAllRanges();
    s.addRange(r);
  }

  /**
   * opts: el (contenteditable element), file, id, cor, editavel (bool, default true),
   * focarAoCarregar (bool), onCor(cor), onSalvo(), onErro(msg).
   * Returns { iniciar, recarregar, salvar, marcar, definirCor, setEditavel, destruir,
   * get file, get id, get cor, get hash, get dirty, get carregada }.
   */
  function criarEditor(opts) {
    const editor = opts.el;
    let file = opts.file;
    const id = opts.id;
    let cor = CORES.includes(opts.cor) ? opts.cor : 'amarelo';
    let editavel = opts.editavel !== false;
    let carregada = false;
    let dirty = false;
    let timer = null;
    let salvando = Promise.resolve();
    let ultimoSalvo = 0;      // time of our last save, to ignore our own folder events
    let emVoo = false;        // a save is in flight
    let destruido = false;
    // Hash of the version the editor shows (from the last read it applied, or its last save).
    // Sent with every save as the expected version: a read that was not applied never counts.
    let base = null;
    let recarga = null;       // reload scheduled for after the 2 s own-save window
    let carregando = null;    // first load in flight

    function aplicarCor(c) {
      cor = CORES.includes(c) ? c : 'amarelo';
      if (opts.onCor) opts.onCor(cor);
    }

    function agendarRecarga(ms) {
      clearTimeout(recarga);
      recarga = setTimeout(() => {
        recarga = null;
        recarregar();
      }, ms);
    }

    function excluirDaTela() {
      dirty = false;
      carregada = false;
      destruir();
      editor.innerHTML = '';
      editor.contentEditable = 'false';
      if (opts.onExcluida) opts.onExcluida();
    }

    // List snapshots already contain authenticated, sanitized HTML. Avoid rereading the
    // entire sync directory separately for each visible card.
    function aplicar(n, inicial = !carregada) {
      if (destruido || n.id !== id) return false;
      if (!inicial) {
        if (n.hash === base) return true;
        if (dirty || emVoo || timer !== null) return false;
        if (Date.now() - ultimoSalvo < 2000) return false;
      }
      aplicarCor(n.cor);
      if (editor.innerHTML !== n.html) {
        const tinhaFoco = document.activeElement === editor;
        editor.innerHTML = n.html;
        if (tinhaFoco && !inicial) cursorNoFim(editor);
      }
      base = n.hash;
      if (inicial) {
        editor.contentEditable = editavel ? 'true' : 'false';
        if (opts.focarAoCarregar) cursorNoFim(editor);
      }
      carregada = true;
      return true;
    }

    async function carregar(inicial) {
      if (destruido) return false;
      try {
        const n = await invoke('ler_nota', { file });
        if (destruido) return false;
        if (!inicial && n.hash !== base && Date.now() - ultimoSalvo < 2000) {
          agendarRecarga(2050 - (Date.now() - ultimoSalvo));
          return false;
        }
        return aplicar(n, inicial);
      } catch (e) {
        if (String(e) === 'Nota excluída') excluirDaTela();
        else if (inicial && opts.onErro) opts.onErro(String(e));
        return false;
      }
    }

    function marcar() {
      if (!carregada || destruido) return;
      dirty = true;
      clearTimeout(timer);
      timer = setTimeout(salvar, DEBOUNCE_MS);
    }

    // Saves are chained so two never run at once; resolves to an error string or null.
    function salvar() {
      clearTimeout(timer);
      timer = null;
      salvando = salvando.then(async () => {
        if (!dirty || !carregada || destruido) return null;
        const html = htmlParaSalvar(editor);
        dirty = false; // typing during the save marks it dirty again
        emVoo = true;
        try {
          const r = await invoke('salvar_nota', { file, id, cor, html, base });
          ultimoSalvo = Date.now();
          base = r.hash;
          if (r.file !== file) file = r.file;
          if (opts.onSalvo) opts.onSalvo();
          return null;
        } catch (e) {
          if (String(e) === 'Nota excluída') {
            excluirDaTela();
            return null;
          }
          dirty = true;
          if (opts.onErro) opts.onErro(String(e));
          return String(e);
        } finally {
          emVoo = false;
        }
      });
      return salvando;
    }

    // Reload after another window or the list changed the note. Skipped while this editor
    // has edits of its own. Its next save updates the same ID, never a copy.
    // First load, shared: a second caller waits for the load in flight instead of starting another.
    function iniciar() {
      if (carregada) return Promise.resolve(true);
      if (!carregando) carregando = carregar(true).finally(() => { carregando = null; });
      return carregando;
    }

    // Before the first load this (re)tries it, so a failed first load recovers on the next event.
    function recarregar() {
      if (destruido) return Promise.resolve(false);
      if (!carregada) return iniciar();
      if (dirty || emVoo || timer !== null) return Promise.resolve(false);
      return carregar(false);
    }

    function definirCor(c) {
      if (!carregada || destruido || c === cor || !CORES.includes(c)) return null;
      aplicarCor(c);
      dirty = true;
      return salvar();
    }

    function setEditavel(b) {
      editavel = !!b;
      if (carregada) editor.contentEditable = editavel ? 'true' : 'false';
      if (!editavel && document.activeElement === editor) editor.blur();
    }

    function destruir() {
      destruido = true;
      clearTimeout(timer);
      clearTimeout(recarga);
      timer = null;
      recarga = null;
    }

    // Paste as plain text: rich HTML from other apps would carry styles the note cannot keep.
    editor.addEventListener('input', marcar);
    editor.addEventListener('paste', (ev) => {
      ev.preventDefault();
      const texto = (ev.clipboardData && ev.clipboardData.getData('text/plain')) || '';
      document.execCommand('insertText', false, texto);
    });
    editor.addEventListener('drop', (ev) => ev.preventDefault());

    return {
      iniciar,
      aplicar,
      recarregar,
      salvar,
      marcar,
      definirCor,
      setEditavel,
      destruir,
      get file() { return file; },
      get id() { return id; },
      get cor() { return cor; },
      get hash() { return base; },
      get dirty() { return dirty || emVoo || timer !== null; },
      get carregada() { return carregada; },
    };
  }

  // Fechar popovers: a click outside or Escape closes every open color popover.
  const abertos = new Set();
  document.addEventListener('mousedown', (ev) => {
    for (const p of [...abertos]) if (!p.el.contains(ev.target)) p.fechar();
  });
  document.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape') for (const p of [...abertos]) p.fechar();
  });

  /**
   * The colored dot (●) with its popover of 4 colors. onEscolher(cor) runs when a color is
   * picked; the caller saves it. setCor(cor) shows the current color.
   */
  function criarMarcador({ onEscolher }) {
    const wrap = document.createElement('span');
    wrap.className = 'marcador-wrap';

    const botao = document.createElement('button');
    botao.type = 'button';
    botao.title = 'Cor da nota';
    botao.setAttribute('aria-haspopup', 'true');

    const paleta = document.createElement('div');
    paleta.className = 'paleta';
    paleta.hidden = true;
    let habilitado = true;

    const itens = {};
    for (const c of CORES) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'm-' + c;
      b.title = NOMES[c];
      b.addEventListener('mousedown', (ev) => ev.preventDefault()); // keep the editor selection
      b.addEventListener('click', () => {
        fechar();
        if (habilitado) onEscolher(c);
      });
      paleta.appendChild(b);
      itens[c] = b;
    }

    function fechar() {
      paleta.hidden = true;
      abertos.delete(popover);
    }
    const popover = { el: wrap, fechar };

    botao.addEventListener('mousedown', (ev) => ev.preventDefault());
    botao.addEventListener('click', () => {
      if (!habilitado) return;
      if (paleta.hidden) {
        // Fixed position under (or above) the dot, so the list's scroll area cannot clip it.
        const r = botao.getBoundingClientRect();
        paleta.hidden = false;
        const { offsetWidth: largura, offsetHeight: altura } = paleta;
        const esquerda = Math.max(4, Math.min(r.left - 6, window.innerWidth - largura - 4));
        const abaixo = r.bottom + 6;
        const topo = abaixo + altura > window.innerHeight ? r.top - altura - 6 : abaixo;
        paleta.style.left = esquerda + 'px';
        paleta.style.top = Math.max(4, topo) + 'px';
        abertos.add(popover);
      } else {
        fechar();
      }
    });

    wrap.appendChild(botao);
    wrap.appendChild(paleta);

    return {
      el: wrap,
      fechar,
      setHabilitado(b) {
        habilitado = !!b;
        botao.disabled = !habilitado;
        if (!habilitado) fechar();
      },
      setCor(c) {
        const cor = CORES.includes(c) ? c : 'amarelo';
        botao.className = 'marcador m-' + cor;
        for (const k of CORES) itens[k].classList.toggle('ativa', k === cor);
      },
    };
  }

  // Resolves with `msg` if the promise is not settled within `ms` (close flushes must not hang).
  function comLimite(promessa, ms, msg) {
    return Promise.race([promessa, new Promise((r) => setTimeout(() => r(msg), ms))]);
  }

  window.NotasEditor = { criarEditor, criarMarcador, comLimite, CORES, NOMES };
})();
