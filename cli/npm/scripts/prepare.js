#!/usr/bin/env node
'use strict';

// Build and stage the binary before `npm pack`/`npm publish`.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const root = path.join(__dirname, '..');
const manifest = path.join(root, '..', 'Cargo.toml');
const build = spawnSync('cargo', ['build', '--release', '--manifest-path', manifest], {
  stdio: 'inherit',
});
if (build.status !== 0) {
  process.exit(build.status === null ? 1 : build.status);
}

const source = path.join(root, '..', 'target', 'release', 'ciacco.exe');
const target = path.join(root, 'bin', 'ciacco.exe');
fs.copyFileSync(source, target);
console.log(`npm: staged ${target}`);
