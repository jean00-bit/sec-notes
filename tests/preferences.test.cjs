// Run with node --test tests/preferences.test.cjs. No dependencies or live vault.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const ui = file => fs.readFileSync(path.join(__dirname, '../ui', file), 'utf8');
const tick = () => new Promise(resolve => setImmediate(resolve));
const defaults = { fonte: 14, opacidade: 74, lembrar: true, atalhos: true };

async function setup(view = 'list', extra = {}, reject = '') {
  function element() {
    const actions = new Map(), attrs = new Map();
    return {
      addEventListener: (key, listener) => actions.set(key, listener),
      fire: (key, event = {}) => actions.get(key)({ preventDefault() {}, ...event }),
      getAttribute: key => attrs.get(key),
      setAttribute: (key, value) => attrs.set(key, value),
    };
  }
  const html = ui(view + '.html');
  const nodes = {};
  for (const [tag, id] of html.matchAll(/<[^>]+\bid="([^"]+)"[^>]*>/g)) {
    assert.ok(!nodes[id], id);
    nodes[id] = Object.assign(element(), { hidden: /\bhidden\b/.test(tag), disabled: /\bdisabled\b/.test(tag) });
  }
  const style = {}, events = {}, calls = [];
  const data = { preferencias: { ...defaults }, fixada: false, windows: true, indisponiveis: [], ...extra };
  const invoke = async (name, args) => {
    calls.push([name, args]);
    if (name === reject) throw new Error('Falha de teste');
    if (name === 'estado_inicial') return { pasta: 'C:/Cofre' };
    if (name === 'configurar') data.preferencias = args.ajustes;
    return data;
  };
  const window = { __TAURI__: { core: { invoke }, event: { listen: (n, fn) => { events[n] = fn; } } } };
  const document = Object.assign(element(), {
    getElementById: id => nodes[id],
    documentElement: { style: { setProperty: (k, v) => { style[k] = v; } } },
  });
  vm.runInNewContext(ui('preferencias.js'), { window, document, URLSearchParams, location: { search: '?file=a.note' } });
  await tick();
  const key = (key, extra = {}) => document.fire('keydown', {
    key, ctrlKey: true, altKey: true, getModifierState: () => false, ...extra,
  });
  return { nodes, style, events, calls, key, api: window.NotasPreferencias };
}

test('settings are saved explicitly, broadcast and reset', async () => {
  const { nodes: n, style, events, calls, key } = await setup();
  n['b-pasta'].fire('click');
  await tick();
  assert.equal(n['pasta-atual'].textContent, 'C:/Cofre');
  n.fonte.value = '20'; n.opacidade.value = '95'; n.lembrar.checked = false;
  n.preferencias.fire('input');
  assert.equal(n['valor-fonte'].value, '20 px');
  assert.equal(style['--fonte-notas'], '14px');
  await n.preferencias.fire('submit');
  assert.equal(calls.at(-1)[1].ajustes.lembrar, false);
  assert.equal(style['--fonte-notas'], '20px');
  assert.equal(style['--a-fundo'], '95%');
  events['preferencias-mudaram']({ payload: defaults });
  assert.equal(style['--a-fundo'], '74%');
  n.padrao.fire('click');
  assert.equal(n.lembrar.checked, true);
  key('Escape');
  assert.equal(n['painel-pasta'].hidden, true);
});
test('windows hotkeys are never executed twice, collisions are reported', async () => {
  const { nodes: n, calls, key } = await setup('list', { indisponiveis: ['Ctrl+Alt+B'] });
  key('n'); key('l'); key('b');
  assert.deepEqual(calls.map(c => c[0]), ['preferencias']);
  assert.match(n['aviso-atalhos'].textContent, /Ctrl\+Alt\+B/);
  assert.equal(n['aviso-atalhos'].hidden, false);
});
test('local shortcuts handle modifiers, opt-out and repeat', async () => {
  const { calls, key, events } = await setup('note', { windows: false });
  key('n'); key('l'); key('b'); key('n', { repeat: true }); key('n', { ctrlKey: false });
  key('b', { getModifierState: () => true });
  events['preferencias-mudaram']({ payload: { ...defaults, atalhos: false } });
  key('n');
  assert.deepEqual(calls.map(c => c[0]), ['preferencias', 'nova_nota', 'abrir_lista', 'bloquear']);
});
test('pin restores and toggles per note', async () => {
  const { nodes: n, calls } = await setup('note', { fixada: true });
  const pin = n['b-fixar'];
  assert.equal(pin.getAttribute('aria-pressed'), 'true');
  await pin.fire('click');
  assert.equal(calls.at(-1)[1].fixada, false);
  assert.equal(pin.getAttribute('aria-pressed'), 'false');
  await pin.fire('click');
  assert.equal(calls.at(-1)[1].fixada, true);
});
test('pin failure keeps previous state and surfaces error', async () => {
  const { nodes: n } = await setup('note', {}, 'fixar_nota');
  await n['b-fixar'].fire('click');
  assert.equal(n['b-fixar'].getAttribute('aria-pressed'), 'false');
  assert.equal(n['b-fixar'].disabled, false);
  assert.match(n.faixa.textContent, /Falha/);
});
test('window management never sends a delete command', async () => {
  const { nodes: n, calls, api } = await setup();
  api.contagem(0);
  assert.ok(n.organizar.disabled && n.recolher.disabled);
  api.contagem(3);
  assert.match(n['total-janelas'].textContent, /3 notas/);
  for (const acao of ['organizar', 'recolher']) {
    n['b-janelas'].fire('click');
    assert.equal(n['painel-janelas'].hidden, false);
    await n[acao].fire('click');
    assert.equal(calls.at(-1)[0], 'gerenciar_janelas');
    assert.equal(calls.at(-1)[1].acao, acao);
  }
  assert.ok(!calls.some(([name]) => name === 'excluir_nota'));
});
test('failed save leaves previous preferences applied', async () => {
  const { nodes: n, style } = await setup('list', {}, 'configurar');
  n.fonte.value = 23;
  await n.preferencias.fire('submit');
  assert.equal(style['--fonte-notas'], '14px');
  assert.match(n['status-ajustes'].textContent, /Falha/);
});
