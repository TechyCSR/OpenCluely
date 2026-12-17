// Downloads the sherpa-onnx runtime for Windows x64 from the sherpa-onnx GitHub release and puts
// sherpa-onnx-c-api.dll and onnxruntime.dll into src-tauri/sherpa-onnx (not in git). The NSIS
// installer takes the 2 DLLs from there, and debug builds load them from there. The archive and
// both DLLs must match the SHA-256 values below. sherpa-onnx is licensed under the Apache
// License 2.0.
//
// Usage: npm run fetch:sherpa-onnx

import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// The version must be the one that src-tauri/src/stt/sherpa_runtime.rs declares.
const VERSION = '2.0.4';
const NAME = `sherpa-onnx-v${VERSION}-win-x64-shared-MT-Release-lib`;
const ARCHIVE_URL =
  `https://github.com/k2-fsa/sherpa-onnx/releases/download/v${VERSION}/${NAME}.tar.bz2`;
const ARCHIVE_SHA256 = '895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050';
const DLLS = {
  'sherpa-onnx-c-api.dll': '31e8f5556639c8688dee865499f7684f40751bf4b7ffbc506bfdd5d1181991e4',
  'onnxruntime.dll': '7f66f939a881baf4f46a2216496798edf4a1429878b646d12674aa62f27d8a25',
};

const outDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri', 'sherpa-onnx');
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const isCurrent = ([name, hash]) => {
  const path = join(outDir, name);
  return existsSync(path) && sha256(readFileSync(path)) === hash;
};

async function main() {
  if (Object.entries(DLLS).every(isCurrent)) {
    console.log(`sherpa-onnx ${VERSION} runtime is already in ${outDir}`);
    return;
  }

  console.log(`Downloading ${ARCHIVE_URL}`);
  const response = await fetch(ARCHIVE_URL);
  if (!response.ok) {
    throw new Error(`download failed: HTTP ${response.status}`);
  }
  const archive = Buffer.from(await response.arrayBuffer());
  const archiveHash = sha256(archive);
  if (archiveHash !== ARCHIVE_SHA256) {
    throw new Error(`archive SHA-256 is ${archiveHash}, expected ${ARCHIVE_SHA256}`);
  }

  const work = mkdtempSync(join(tmpdir(), 'sherpa-onnx-'));
  try {
    const archivePath = join(work, `${NAME}.tar.bz2`);
    writeFileSync(archivePath, archive);
    // On Windows, use the tar of Windows (bsdtar): it reads .tar.bz2 and takes C:\ paths.
    const tar =
      process.platform === 'win32'
        ? join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe')
        : 'tar';
    const members = Object.keys(DLLS).map((name) => `${NAME}/lib/${name}`);
    execFileSync(tar, ['-xjf', archivePath, '-C', work, ...members], { stdio: 'inherit' });

    mkdirSync(outDir, { recursive: true });
    for (const [name, hash] of Object.entries(DLLS)) {
      const extracted = join(work, NAME, 'lib', name);
      const dllHash = sha256(readFileSync(extracted));
      if (dllHash !== hash) {
        throw new Error(`${name} SHA-256 is ${dllHash}, expected ${hash}`);
      }
      // Copy, then rename, so that a stopped run never leaves half a DLL.
      const partial = join(outDir, `${name}.partial`);
      copyFileSync(extracted, partial);
      renameSync(partial, join(outDir, name));
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  console.log(`sherpa-onnx ${VERSION}: ${Object.keys(DLLS).join(' and ')} are in ${outDir}`);
}

main().catch((error) => {
  console.error(`fetch-sherpa-onnx: ${error.message}`);
  process.exitCode = 1;
});
