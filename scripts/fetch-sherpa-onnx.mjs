// Downloads the sherpa-onnx runtime for Windows x64 from the sherpa-onnx GitHub release and puts
// sherpa-onnx-c-api.dll and onnxruntime.dll into src-tauri/sherpa-onnx (not in git). The NSIS
// installer takes the 2 DLLs from there, and debug builds load them from there. The archive and
// both DLLs must match the SHA-256 values below. The script also gets the license texts that
// must ship with the DLLs: sherpa-onnx is licensed under the Apache License 2.0, and onnxruntime
// under the MIT License.
//
// Usage: npm run fetch:sherpa-onnx

import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import {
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
// The license texts from the release tags of the 2 DLLs. onnxruntime.dll is version 1.28.2, and it
// also contains third-party code, listed in its ThirdPartyNotices.txt.
const ONNXRUNTIME_TAG = 'v1.28.2';
const LICENSES = {
  'sherpa-onnx-LICENSE.txt': [
    `https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v${VERSION}/LICENSE`,
    'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30',
  ],
  'onnxruntime-LICENSE.txt': [
    `https://raw.githubusercontent.com/microsoft/onnxruntime/${ONNXRUNTIME_TAG}/LICENSE`,
    '2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c',
  ],
  'onnxruntime-ThirdPartyNotices.txt': [
    `https://raw.githubusercontent.com/microsoft/onnxruntime/${ONNXRUNTIME_TAG}/ThirdPartyNotices.txt`,
    '0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2',
  ],
};

const outDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri', 'sherpa-onnx');
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const isCurrent = ([name, hash]) => {
  const path = join(outDir, name);
  return existsSync(path) && sha256(readFileSync(path)) === hash;
};

async function download(url) {
  console.log(`Downloading ${url}`);
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`download of ${url} failed: HTTP ${response.status}`);
  }
  return Buffer.from(await response.arrayBuffer());
}

// Writes a file that must match its SHA-256. Write, then rename, so that a stopped run never
// leaves half a file.
function writeChecked(name, bytes, hash) {
  const actual = sha256(bytes);
  if (actual !== hash) {
    throw new Error(`${name} SHA-256 is ${actual}, expected ${hash}`);
  }
  const partial = join(outDir, `${name}.partial`);
  writeFileSync(partial, bytes);
  renameSync(partial, join(outDir, name));
}

async function fetchDlls() {
  const archive = await download(ARCHIVE_URL);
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

    for (const [name, hash] of Object.entries(DLLS)) {
      writeChecked(name, readFileSync(join(work, NAME, 'lib', name)), hash);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

async function main() {
  const dllsReady = Object.entries(DLLS).every(isCurrent);
  const missingLicenses = Object.entries(LICENSES).filter(
    ([name, [, hash]]) => !isCurrent([name, hash]),
  );
  if (dllsReady && missingLicenses.length === 0) {
    console.log(`sherpa-onnx ${VERSION} runtime is already in ${outDir}`);
    return;
  }

  mkdirSync(outDir, { recursive: true });
  if (!dllsReady) {
    await fetchDlls();
  }
  for (const [name, [url, hash]] of missingLicenses) {
    writeChecked(name, await download(url), hash);
  }
  console.log(`sherpa-onnx ${VERSION}: the 2 DLLs and their license texts are in ${outDir}`);
}

main().catch((error) => {
  console.error(`fetch-sherpa-onnx: ${error.message}`);
  process.exitCode = 1;
});
