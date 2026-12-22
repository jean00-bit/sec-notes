// Preferences are stored by the Rust backend, never in webview storage.
(() => {
  'use strict';
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const $ = (id) => document.getElementById(id);
  const nota = !!$('b-fixar');
  let atual;
  let windows = true;
  let abertas = 0;
  let gerenciando = false;

  function erro(e) {
    const alvo = $(nota ? 'faixa' : 'erro');
    alvo.textContent = String(e);
    alvo.hidden = false;
  }

  function aplicar(p) {
    atual = p;
    const estilo = document.documentElement.style;
    estilo.setProperty('--fonte-notas', p.fonte + 'px');
    estilo.setProperty('--a-fundo', p.opacidade + '%');
  }

  function marcar(fixada) {
    const b = $('b-fixar');
    b.setAttribute('aria-pressed', String(fixada));
    b.title = fixada ? 'Desafixar nota' : 'Fixar por cima';
    b.setAttribute('aria-label', b.title);
  }

  function mostrarValores() {
    $('valor-fonte').value = $('fonte').value + ' px';
    $('valor-opacidade').value = $('opacidade').value + '%';
  }

  function preencher(p) {
    $('fonte').value = p.fonte;
    $('opacidade').value = p.opacidade;
    $('lembrar').checked = p.lembrar;
    $('atalhos').checked = p.atalhos;
    mostrarValores();
  }

  function carregar(dados) {
    aplicar(dados.preferencias);
    windows = dados.windows;
    if (nota) {
      if (dados.fixada !== null) {
        marcar(dados.fixada);
        $('b-fixar').disabled = false;
      }
      return;
    }
    preencher(atual);
    $('tipo-atalhos').textContent = windows ? 'Atalhos globais' : 'Atalhos dentro do aplicativo';
    $('aviso-atalhos').hidden = !dados.indisponiveis.length;
    $('aviso-atalhos').textContent = 'Indisponíveis neste PC: ' + dados.indisponiveis.join(', ');
  }

  function painel(nome) {
    for (const id of ['pasta', 'janelas']) {
      $('painel-' + id).hidden = id !== nome;
      $('b-' + id).setAttribute('aria-expanded', String(id === nome));
    }
    if (nome === 'pasta') {
      $('status-ajustes').hidden = true;
      $('painel-pasta').scrollTop = 0;
      if (atual) preencher(atual);
      invoke('estado_inicial').then(({ pasta }) => { $('pasta-atual').textContent = pasta || ''; }).catch(erro);
    }
  }

  function contagem(n) {
    abertas = n;
    $('total-janelas').textContent = n === 0 ? 'Nenhuma nota aberta' :
      (n === 1 ? '1 nota aberta' : n + ' notas abertas');
    $('organizar').disabled = $('recolher').disabled = gerenciando || !n;
  }

  if (nota) {
    const b = $('b-fixar');
    listen('fixacao-inicial', ({ payload }) => {
      marcar(payload);
      b.disabled = false;
    });
    b.addEventListener('click', async () => {
      const fixada = b.getAttribute('aria-pressed') !== 'true';
      b.disabled = true;
      try {
        await invoke('fixar_nota', { fixada });
        marcar(fixada);
      } catch (e) { erro(e); }
      finally { b.disabled = false; }
    });
    listen('erro-fixacao', ({ payload: [file, msg] }) => {
      if (file === new URLSearchParams(location.search).get('file')) {
        marcar(false);
        erro(msg);
      }
    });
  } else {
    window.NotasPreferencias = { contagem, fechar: () => painel(null) };
    for (const id of ['pasta', 'janelas']) {
      $('b-' + id).addEventListener('click', () => painel($('painel-' + id).hidden ? id : null));
    }
    $('b-fechar-painel').addEventListener('click', () => painel(null));
    $('preferencias').addEventListener('input', () => {
      mostrarValores();
      $('status-ajustes').hidden = true;
    });
    $('padrao').addEventListener('click', () => {
      preencher({ fonte: 14, opacidade: 74, lembrar: true, atalhos: true });
      $('status-ajustes').hidden = true;
    });
    $('preferencias').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const ajustes = {
        fonte: Number($('fonte').value), opacidade: Number($('opacidade').value),
        lembrar: $('lembrar').checked, atalhos: $('atalhos').checked,
      };
      $('salvar-ajustes').disabled = true;
      try {
        carregar(await invoke('configurar', { ajustes }));
        $('status-ajustes').textContent = 'Configurações salvas';
      } catch (e) { $('status-ajustes').textContent = String(e); }
      finally {
        $('salvar-ajustes').disabled = false;
        $('status-ajustes').hidden = false;
      }
    });
    for (const acao of ['organizar', 'recolher']) {
      $(acao).addEventListener('click', async () => {
        gerenciando = true;
        contagem(abertas);
        try {
          await invoke('gerenciar_janelas', { acao });
          painel(null);
        } catch (e) { erro(e); }
        finally { gerenciando = false; contagem(abertas); }
      });
    }
  }

  document.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape' && !nota) painel(null);
    if (windows || !atual?.atalhos || ev.repeat || ev.isComposing || !ev.ctrlKey ||
        !ev.altKey || ev.shiftKey || ev.metaKey || ev.getModifierState('AltGraph')) return;
    const cmd = { n: 'nova_nota', l: 'abrir_lista', b: 'bloquear' }[ev.key.toLowerCase()];
    if (cmd) {
      ev.preventDefault();
      invoke(cmd).catch(erro);
    }
  });

  listen('preferencias-mudaram', ({ payload }) => aplicar(payload));
  async function iniciar() {
    let dados = await invoke('preferencias');
    // WebView initialization can overlap native window registration.
    for (let i = 0; nota && dados.fixada === null && i < 10; i++) {
      await new Promise(resolve => setTimeout(resolve, 50));
      dados = await invoke('preferencias');
    }
    carregar(dados);
  }
  iniciar().catch(erro);
})();
