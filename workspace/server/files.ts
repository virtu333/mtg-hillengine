import { closeSync, fsyncSync, openSync, renameSync, rmSync, writeSync } from 'node:fs';
import { randomBytes } from 'node:crypto';

/**
 * Write a file so a crash or restart never leaves a half-written one: the bytes go to a temp
 * file in the same directory, are flushed to disk, and the temp file is renamed over the target.
 */
export function writeFileAtomic(file: string, data: Uint8Array) {
  const tmp = `${file}.tmp-${randomBytes(6).toString('hex')}`;
  try {
    const fd = openSync(tmp, 'w');
    try {
      let off = 0;
      while (off < data.length) off += writeSync(fd, data, off, data.length - off);
      fsyncSync(fd);
    } finally { closeSync(fd); }
    renameSync(tmp, file);
  } catch (e) {
    rmSync(tmp, { force: true });
    throw e;
  }
}
