// Regression guard: transformJsx() options must be camelCase.
//
// napi-rs converts the JsTransformOptions Rust fields to camelCase at the JS
// boundary, so the binary reads moduleName/delegateEvents/wrapConditionals/
// contextToCustomElements/sourceMap. Passing snake_case fails SILENTLY and
// PARTIALLY: filename, generate and hydratable are single words and unaffected,
// so builds keep succeeding and dom/ssr selection keeps working while every
// multi-word option is dropped.
//
// The observable casualty is the source map, which is what this asserts.
// binding.d.ts is the authoritative signature; if a typechecker disagrees with
// it, the installed solid-jsx-oxc is stale — fix the workspace link, not the
// call site.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import solidOxc from '../dist/index.js';

const SOURCE = 'const a = <div>hi</div>;\n';

function pluginContext() {
  return {
    error(message) {
      throw new Error(String(message));
    },
  };
}

async function runTransform() {
  const plugin = solidOxc();
  plugin.configResolved({ command: 'build', build: {} });
  await plugin.buildStart.call(pluginContext());
  return plugin.transform.call(pluginContext(), SOURCE, '/virtual/casing-probe.jsx', undefined);
}

test('the plugin transforms JSX', async () => {
  const result = await runTransform();
  assert.ok(result, 'transform returned nothing for a .jsx file');
  // The markup survives inside a template literal, so assert on the runtime
  // import rather than the absence of angle brackets.
  assert.match(result.code, /from ["']solid-js\/web["']/, 'no solid-js/web runtime import');
});

test('sourceMap reaches the transform (camelCase option keys)', async () => {
  const result = await runTransform();
  assert.ok(
    result.map,
    'No source map. The wrapper is passing option keys the NAPI boundary does ' +
      'not read — almost certainly snake_case (source_map) instead of camelCase ' +
      '(sourceMap). See docs in laddice-v2: architecture/infra/solid-jsx-oxc.md',
  );
});

test('the binary honours camelCase and ignores snake_case', async () => {
  const { transformJsx } = await import('solid-jsx-oxc');
  const camel = transformJsx(SOURCE, { filename: 'probe.jsx', sourceMap: true });
  const snake = transformJsx(SOURCE, { filename: 'probe.jsx', source_map: true });

  assert.ok(camel.map, 'camelCase sourceMap produced no map — the NAPI contract changed');
  assert.equal(
    snake.map,
    undefined,
    'snake_case source_map produced a map. If napi-rs gained snake_case aliases, ' +
      'this guard is obsolete and the surrounding docs need revisiting.',
  );
});
