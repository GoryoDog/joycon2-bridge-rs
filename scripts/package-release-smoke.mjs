import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { captured, isMain, parseArgs } from './package-release-lib.mjs';

export function assertDemo(demo) {
  const snapshot = demo.snapshot;
  assert.equal(snapshot.running, false);
  assert.equal(snapshot.mock, true);
  assert.equal(snapshot.hardware_verified, false);
  assert.equal(snapshot.neutralized, true);
  assert.equal(snapshot.held_keys, 0);
  assert.equal(snapshot.phase, 'stopped');
  assert.equal(Object.keys(snapshot.controllers).length, 2);
  for (const id of ['joycon-left', 'joycon-right']) assert.equal(snapshot.controllers[id].reports, 30, id);
  const firstDesktop = demo.events.findIndex(event => event.type !== 'gamepad');
  assert(firstDesktop > 0, 'Starts with gamepad');
  const pad = demo.events.slice(0, firstDesktop);
  assert(pad.some(({state}) => state.buttons.includes('L') && state.buttons.includes('R')), 'Both sides merged');
  assert.deepEqual(pad.at(-1).state, {buttons: [], left: [2048,2048], right: [2048,2048], accel: [0,0,0], gyro: [0,0,0], left_accel: [0,0,0], left_gyro: [0,0,0], rails: [0,0]});
  for (const event of demo.events.slice(firstDesktop)) {
    if (event.type === 'gamepad') assert.deepEqual(event.state, pad.at(-1).state, 'Shutdown repeats only neutral state');
  }
  assert(demo.events.some((event) => event.type === 'keyboard' && event.pressed.includes(225)), 'Shift press is observable');
  assert(demo.events.some((event) => event.type === 'keyboard' && event.pressed.length === 0), 'Keyboard is released');
  assert(demo.events.some((event) => event.type === 'mouse' && event.buttons === 1), 'Mouse press is observable');
  const lastKeyboard = demo.events.filter((event) => event.type === 'keyboard').at(-1);
  const lastMouse = demo.events.filter((event) => event.type === 'mouse').at(-1);
  assert.deepEqual(lastKeyboard.pressed, []);
  assert.equal(lastMouse.buttons, 0);
  assert.equal(lastMouse.dx, 0);
  assert.equal(lastMouse.dy, 0);
}

export async function smoke(app) {
  const temporary = await mkdtemp(path.join(tmpdir(), 'jc2-smoke-'));
  try {
    const state = path.join(temporary, 'state');
    const config = path.join(state, 'config.json');
    const common = ['--config', config, '--state-dir', state];
    captured(app, [...common, 'init-config']);
    const saved = JSON.parse(await readFile(config, 'utf8'));
    assert(saved && typeof saved === 'object');
    assert.equal(saved.mapping.profile, 'joy_con_pair');
    assert.equal(saved.mapping.gyro_source, 'right');
    const demo = JSON.parse(captured(app, [...common, 'demo', '--duration-ms', '300', '--json']));
    assertDemo(demo);
    const doctor = JSON.parse(captured(app, [...common, 'doctor', '--json']));
    assert.equal(doctor.hardware_verified, false);
    assert.equal(typeof doctor.version, 'string');
    assert.equal(typeof doctor.platform, 'string');
    for (const field of ['configuration', 'adapters', 'drivers']) assert(Object.hasOwn(doctor, field), field);
    console.log('MOCK_VERIFIED: two controllers, 60 reports, press/release, neutral stop, init-config and doctor JSON');
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

if (isMain(import.meta.url)) {
  const options = parseArgs(process.argv.slice(2), ['app']);
  if (!options.app) throw new Error('--app is required');
  smoke(path.resolve(options.app)).catch((error) => { console.error(error); process.exitCode = 1; });
}
