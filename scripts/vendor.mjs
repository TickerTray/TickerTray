// Copies the pinned Lightweight Charts standalone build into ui/vendor (run after npm install).
import { copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

const src = join('node_modules', 'lightweight-charts', 'dist', 'lightweight-charts.standalone.production.js');
const dir = join('ui', 'vendor');
mkdirSync(dir, { recursive: true });
copyFileSync(src, join(dir, 'lightweight-charts.js'));
console.log('vendored', src);
