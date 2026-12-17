import test from 'node:test'
import assert from 'node:assert/strict'
import { parseMusicPreferences, previewMode, familyFor, families, familyNames } from '../src/sound.ts'

test('only supported platform preferences persist', () => {
  assert.deepEqual(parseMusicPreferences('{"wechat":"original","discord":"lift","qq":"protect","oopz":"louder","pid":1,"mic":true}'), {
    wechat:'original',qq:'protect',discord:'lift'
  })
  for (const raw of [null,'','invalid','null','1','{}','["lift"]','{"wechat":["original"]}']) {
    assert.deepEqual(parseMusicPreferences(raw),{})
  }
  for (const f of families) assert.equal(familyFor(familyNames[f]), f)
  assert.equal(familyFor('QQ 音乐'),null)
  assert.equal(familyFor('Unknown'),null)
})

test('preview follows client, master bypass and exclusive levelling', () => {
  for (const f of [...families,null]) {
    assert.equal(previewMode(f,{},true,false),f==='wechat'?'lift':'protect')
    assert.equal(previewMode(f,{},false,false),'original')
    assert.equal(previewMode(f,{},true,true),'protect')
    if (f) {
      assert.equal(previewMode(f,{[f]:'lift'},true,true),'protect')
      assert.equal(previewMode(f,{[f]:'original'},true,true),'original')
      assert.equal(previewMode(f,{[f]:'lift'},true,false),'lift')
    }
  }
})
