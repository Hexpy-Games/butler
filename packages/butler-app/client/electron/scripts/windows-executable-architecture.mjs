import { closeSync, openSync, readSync } from "node:fs";

export function windowsExecutableArchitecture(path) {
  const file = openSync(path, "r");
  try {
    const offset = Buffer.alloc(4);
    const header = Buffer.alloc(6);
    if (readSync(file, offset, 0, offset.length, 0x3c) === offset.length &&
        readSync(file, header, 0, header.length, offset.readUInt32LE()) === header.length &&
        header.readUInt32LE() === 0x00004550) {
      const machine = header.readUInt16LE(4);
      if (machine === 0x8664) return "x64";
      if (machine === 0xaa64) return "arm64";
    }
    throw new Error(`Expected a Windows x64 or ARM64 executable: ${path}`);
  } finally {
    closeSync(file);
  }
}
