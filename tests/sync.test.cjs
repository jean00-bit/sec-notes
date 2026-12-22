// Test the real shared editor without an OS webview or live vault.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const code = fs.readFileSync(path.join(__dirname, '../ui/editor.js'), 'utf8');
const id = '0123456789abcdef0123456789abcdef';
const file = id + '.note';

function setup() {
  let note = { file, id, cor: 'amarelo', html: '<b>Windows</b>', hash: 'one' };
  let deleted = false, closed = 0;
  const commands = [];
  const editor = {
    innerHTML: '', contentEditable: 'false', addEventListener() {},
    cloneNode() { return { innerHTML: this.innerHTML, querySelectorAll: () => [] }; },
  };
  const document = { addEventListener() {}, activeElement: null };
  const window = { __TAURI__: { core: { invoke: async (command, args) => {
    commands.push([command, args]);
    if (deleted) throw 'Nota excluída';
    if (command === 'ler_nota') return note;
    if (command === 'salvar_nota') {
      note = { ...note, html: args.html, cor: args.cor, hash: 'saved' };
      return { file, hash: 'saved' };
    }
  } } } };
  vm.runInNewContext(code, { window, document, setTimeout, clearTimeout, Date });
  const ed = window.NotasEditor.criarEditor({ el: editor, file, id, onExcluida: () => closed++ });
  return { ed, editor, commands, get note() { return note; }, change(n) { note = { ...note, ...n }; },
    remove() { deleted = true; }, get closed() { return closed; } };
}

test('list snapshot loads and updates the same editable note without another disk read', () => {
  const ctx = setup();
  assert.ok(ctx.ed.aplicar(ctx.note));
  assert.equal(ctx.editor.innerHTML, '<b>Windows</b>');
  ctx.change({ html: '<i>Omarchy</i>', cor: 'verde', hash: 'two' });
  assert.ok(ctx.ed.aplicar(ctx.note));
  assert.equal(ctx.editor.innerHTML, '<i>Omarchy</i>');
  assert.equal(ctx.ed.cor, 'verde');
  assert.equal(ctx.ed.file, file);
  assert.equal(ctx.commands.length, 0);
});

test('save uses stable ID; pending edits are not replaced by refresh', async () => {
  const ctx = setup();
  await ctx.ed.iniciar();
  ctx.editor.innerHTML = 'Alteração local';
  ctx.ed.marcar();
  ctx.change({ html: 'Releitura', hash: 'two' });
  assert.equal(ctx.ed.aplicar(ctx.note), false);
  await ctx.ed.salvar();
  assert.equal(ctx.commands.at(-1)[0], 'salvar_nota');
  assert.equal(ctx.commands.at(-1)[1].id, id);
  assert.equal(ctx.commands.at(-1)[1].file, file);
  assert.equal(ctx.note.html, 'Alteração local');
  assert.equal(ctx.ed.file, file);
});

test('remote permanent deletion clears an open editor and cannot save again', async () => {
  const ctx = setup();
  await ctx.ed.iniciar();
  ctx.remove();
  await ctx.ed.recarregar();
  assert.equal(ctx.editor.innerHTML, '');
  assert.equal(ctx.editor.contentEditable, 'false');
  assert.equal(ctx.closed, 1);
  ctx.ed.marcar();
  await ctx.ed.salvar();
  assert.ok(!ctx.commands.some(([command]) => command === 'salvar_nota'));
});

test('deletion received during a pending save clears content instead of recreating a note', async () => {
  const ctx = setup();
  await ctx.ed.iniciar();
  ctx.editor.innerHTML = 'Texto';
  ctx.ed.marcar();
  ctx.remove();
  assert.equal(await ctx.ed.salvar(), null);
  assert.equal(ctx.editor.innerHTML, '');
  assert.equal(ctx.closed, 1);
  assert.equal(ctx.ed.dirty, false);
});
