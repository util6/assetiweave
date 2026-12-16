#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

/**
 * #458 / #441 (T04)：零原生依赖的 Windows PE 头子系统解析校验器。
 *
 * 直接按字节解析 PE/COFF 头，读取 Optional Header 中偏移 0x44 处的 u16
 * `Subsystem` 字段，断言 Windows 发布态二进制必须是
 * `IMAGE_SUBSYSTEM_WINDOWS_GUI`（2），而不是 `IMAGE_SUBSYSTEM_WINDOWS_CUI`（3）。
 * 由于完全基于 Buffer 解析，可在 macOS / Linux CI 上直接校验真实 Windows exe。
 */

export const IMAGE_SUBSYSTEM_WINDOWS_GUI = 2;
export const IMAGE_SUBSYSTEM_WINDOWS_CUI = 3;
export const OPTIONAL_HEADER_MAGIC_PE32 = 0x10b;
export const OPTIONAL_HEADER_MAGIC_PE32_PLUS = 0x20b;

const DOS_HEADER_SIZE = 64;
const E_LFANEW_OFFSET = 0x3c;
const PE_SIGNATURE = "PE\0\0";
const COFF_HEADER_SIZE = 20;
const SUBSYSTEM_FIELD_OFFSET = 0x44;
const MIN_OPTIONAL_HEADER_SIZE = SUBSYSTEM_FIELD_OFFSET + 2;

const SUBSYSTEM_NAMES = new Map([
  [0, "Unknown"],
  [1, "Native"],
  [2, "Windows GUI"],
  [3, "Windows Console"],
  [5, "OS/2 Console"],
  [7, "POSIX Console"],
  [9, "Windows CE GUI"],
  [10, "EFI Application"],
  [11, "EFI Boot Service Driver"],
  [12, "EFI Runtime Driver"],
  [13, "EFI ROM"],
  [14, "Xbox"],
  [16, "Windows Boot Application"],
]);

function toBuffer(input) {
  if (input instanceof Uint8Array) {
    return Buffer.isBuffer(input) ? input : Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  }
  throw new TypeError("PE subsystem validation requires a Buffer or Uint8Array");
}

function subsystemName(subsystem) {
  return SUBSYSTEM_NAMES.get(subsystem) ?? `Unknown (${subsystem})`;
}

/**
 * Parse a Windows PE image and return its optional-header subsystem.
 * Throws descriptive errors on malformed or truncated images.
 */
export function parsePeSubsystem(input) {
  const buffer = toBuffer(input);
  if (buffer.length < DOS_HEADER_SIZE) {
    throw new Error(
      `invalid PE image: too small for DOS header (${buffer.length} bytes, need at least ${DOS_HEADER_SIZE})`,
    );
  }
  if (buffer[0] !== 0x4d || buffer[1] !== 0x5a) {
    throw new Error('invalid PE image: missing DOS "MZ" signature');
  }

  const peOffset = buffer.readUInt32LE(E_LFANEW_OFFSET);
  if (peOffset < 4 || peOffset > buffer.length - 4) {
    throw new Error(
      `invalid PE image: e_lfanew 0x${peOffset.toString(16)} out of range for ${buffer.length}-byte image`,
    );
  }
  const peSignature = buffer.toString("latin1", peOffset, peOffset + 4);
  if (peSignature !== PE_SIGNATURE) {
    throw new Error(
      `invalid PE image: missing "PE\\0\\0" signature at e_lfanew 0x${peOffset.toString(16)}`,
    );
  }

  const coffOffset = peOffset + 4;
  if (coffOffset + COFF_HEADER_SIZE > buffer.length) {
    throw new Error(
      `invalid PE image: truncated COFF header at 0x${coffOffset.toString(16)} (file is ${buffer.length} bytes)`,
    );
  }
  const machine = buffer.readUInt16LE(coffOffset);
  const numberOfSections = buffer.readUInt16LE(coffOffset + 2);
  const optionalHeaderSize = buffer.readUInt16LE(coffOffset + 16);
  if (numberOfSections < 1) {
    throw new Error("invalid PE image: COFF header declares zero sections");
  }

  const optionalHeaderOffset = coffOffset + COFF_HEADER_SIZE;
  if (optionalHeaderSize < MIN_OPTIONAL_HEADER_SIZE) {
    throw new Error(
      `invalid PE image: optional header size ${optionalHeaderSize} is too small to contain the subsystem field (need at least ${MIN_OPTIONAL_HEADER_SIZE} bytes)`,
    );
  }
  const optionalHeaderEnd = optionalHeaderOffset + optionalHeaderSize;
  if (optionalHeaderEnd > buffer.length) {
    throw new Error(
      `invalid PE image: truncated optional header (declared ${optionalHeaderSize} bytes at 0x${optionalHeaderOffset.toString(16)}, file is ${buffer.length} bytes)`,
    );
  }

  const optionalHeaderMagic = buffer.readUInt16LE(optionalHeaderOffset);
  let format;
  if (optionalHeaderMagic === OPTIONAL_HEADER_MAGIC_PE32) {
    format = "PE32";
  } else if (optionalHeaderMagic === OPTIONAL_HEADER_MAGIC_PE32_PLUS) {
    format = "PE32+";
  } else {
    throw new Error(
      `unsupported PE optional header magic 0x${optionalHeaderMagic.toString(16)} (expected 0x${OPTIONAL_HEADER_MAGIC_PE32.toString(16)} PE32 or 0x${OPTIONAL_HEADER_MAGIC_PE32_PLUS.toString(16)} PE32+)`,
    );
  }

  const subsystemOffset = optionalHeaderOffset + SUBSYSTEM_FIELD_OFFSET;
  const subsystem = buffer.readUInt16LE(subsystemOffset);
  return {
    format,
    optionalHeaderMagic,
    optionalHeaderOffset,
    optionalHeaderSize,
    subsystem,
    subsystemName: subsystemName(subsystem),
    machine,
    numberOfSections,
    e_lfanew: peOffset,
  };
}

/**
 * Assert that a PE image uses the Windows GUI subsystem (2).
 * Console (3) and any other non-GUI value fail with an explicit message.
 */
export function assertWindowsGuiSubsystem(input, label = "") {
  const parsed = parsePeSubsystem(input);
  if (parsed.subsystem !== IMAGE_SUBSYSTEM_WINDOWS_GUI) {
    const prefix = label ? `${label}: ` : "";
    const consoleHint =
      parsed.subsystem === IMAGE_SUBSYSTEM_WINDOWS_CUI
        ? "; Console subsystem (3) opens a black console window in release builds"
        : "";
    throw new Error(
      `${prefix}Windows PE subsystem mismatch: expected Windows GUI subsystem (2), got ${parsed.subsystem} (${parsed.subsystemName})${consoleHint}`,
    );
  }
  return parsed;
}

export function assertWindowsGuiSubsystemFile(filePath) {
  let buffer;
  try {
    buffer = fs.readFileSync(filePath);
  } catch (error) {
    throw new Error(`unable to read Windows executable ${filePath}: ${error.message}`);
  }
  return assertWindowsGuiSubsystem(buffer, filePath);
}

function main() {
  const target = process.argv[2];
  if (!target) {
    console.error("usage: node scripts/pe-subsystem.mjs <path-to-windows-pe-executable>");
    process.exit(2);
  }
  try {
    const parsed = assertWindowsGuiSubsystemFile(path.resolve(target));
    console.log(
      `PE GUI subsystem check passed: ${target} (${parsed.format}, subsystem=${parsed.subsystem} ${parsed.subsystemName})`,
    );
  } catch (error) {
    console.error(`PE GUI subsystem check failed: ${error.message}`);
    process.exit(1);
  }
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  main();
}
