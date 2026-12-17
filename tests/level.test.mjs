import assert from 'node:assert/strict'
import test from 'node:test'
import { advanceLevel, silentLevel } from '../src/level.ts'

const fromDb = db => 10 ** (db / 20)
const read = (peak, ms = 0, last = silentLevel) => advanceLevel(last, peak, ms)
const dial = db => read(fromDb(db)).extent

test('silence, invalid readings and noise below the floor stay dark', () => {
  for (const peak of [0, -1, Infinity, NaN, 0.0001, fromDb(-48.1)]) {
    assert.equal(read(peak).extent, 0)
  }
})

test('arc length increases continuously across the former five steps', () => {
  for (const [db, expected] of [[-48,10],[-40,20],[-32,30],[-26,40.5],[-20,51],[-15,61.5],[-10,72],[-6,81.5]]) {
    assert.ok(Math.abs(dial(db)-expected)<0.001)
  }
  for (let db=-48; db < -2; db+=0.25) assert.ok(dial(db)<dial(db+0.25))
  assert.equal(dial(-2),100)
  assert.ok(dial(-2.01)<91)
  assert.equal(read(1.5).extent,100)
})

test('the high marker and the noise floor do not flicker around their thresholds', () => {
  for (const [db, expected] of [[-48,10],[-2,100]]) {
    let level = read(fromDb(db))
    for (let ms=85; ms<=850; ms+=85) {
      level=read(fromDb(db-1),ms,level)
      assert.equal(level.extent,expected)
    }
    assert.ok(read(fromDb(db-1.6),1150,level).extent<expected)
    assert.ok(dial(db-1)<expected)
    assert.ok(read(fromDb(db-1),2000,level).extent<expected)
  }
})

test('fast rise and a short hold followed by a time-based fade to silence', () => {
  let level = read(1,10,read(0.008))
  for (const [ms,expected] of [[95,100],[135,100],[220,75],[305,50],[390,25],[475,0],[560,0]]) {
    level = read(0,ms,level)
    assert.equal(level.extent,expected)
  }
  assert.equal(read(0,305,read(1,10)).extent,50)
  assert.equal(read(0,700,read(1)).extent,0)
})

test('the falling ring never drops below the current sample', () => {
  const peak=read(1)
  const falling=read(0,305,peak)
  assert.ok(falling.extent<50)
  assert.equal(read(0.4,310,falling).extent,read(0.4).extent)
  assert.equal(read(.04,600,peak).extent,read(.04).extent)
})
