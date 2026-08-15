import { rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
rmSync(path.join(projectRoot, '.test-dist'), {
  recursive: true,
  force: true,
  maxRetries: 3,
  retryDelay: 100,
});

console.log('test dist cleaned');
