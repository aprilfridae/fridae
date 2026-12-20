import {test} from 'node:test';
import assert from 'node:assert/strict';
import {present, splitSpeech} from './supertonic.mjs';

test('preserve narration and pauses across long passages',()=>{
  const line='A wheel appears to spin backwards. '.repeat(40).trim();
  const chunks=splitSpeech(line+' <p:500> It stops.');
  assert.deepEqual(chunks.slice(-2),[500,'It stops.']);
  assert.ok(chunks.slice(0,-2).every(s=>s.length<=220));
  assert.equal(chunks.slice(0,-2).join(' '),line);
});
test('reject empty, oversized and pause-heavy speech',()=>{
  for (const s of ['', '   ', '<p:500>', '<p:900> <p:200>', 'x'.repeat(4001), 'x'.repeat(230), 'x<p:900>'.repeat(52)]) {
    assert.throws(()=>splitSpeech(s));
  }
});

test('missing pack is never advertised as ready', () => {
  assert.equal(present('missing-supertonic-pack'), false);
});
