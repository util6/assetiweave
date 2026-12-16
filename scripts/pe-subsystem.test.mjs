#!/usr/bin/env node

import assert from "node:assert/strict";
import test from "node:test";
import {
  IMAGE_SUBSYSTEM_WINDOWS_CUI,
  IMAGE_SUBSYSTEM_WINDOWS_GUI,
  assertWindowsGuiSubsystem,
  parsePeSubsystem,
} from "./pe-subsystem.mjs";

const DEFAULT_E_LFANEW = 0x80;
const COFF_HEADER_SIZE = 20;
const OPTIONAL_HEADER_MAGIC_PE32 = 0x10b;
const OPTIONAL_HEADER_MAGIC_PE32_PLUS = 0x20b;
const SUBSYSTEM_OFFSET_IN_OPTIONAL_HEADER = 0x44;

/**
 * Build a minimal synthetic PE image with controllable header fields.
 * The layout follows the Windows PE/COFF specification:
 *   DOS header (64 bytes) -> e_lfanew -> "PE\0\0" -> COFF header -> Optional header.
 */
function buildPeFixture({
  format = "PE32+",
  subsystem = IMAGE_SUBSYSTEM_WINDOWS_GUI,
  e_lfanew = DEFAULT_E_LFANEW,
  machine,
  numberOfSections = 1,
  optionalHeaderSize,
  totalSize = 0x200,
  magic,
} = {}) {
  const isPe32Plus = format === "PE32+";
  const optionalMagic = magic ?? (isPe32Plus ? OPTIONAL_HEADER_MAGIC_PE32_PLUS : OPTIONAL_HEADER_MAGIC_PE32);
  const resolvedOptionalSize = optionalHeaderSize ?? (isPe32Plus ? 240 : 224);
  const buffer = Buffer.alloc(totalSize);
  buffer.write("MZ", 0, "ascii");
  buffer.writeUInt32LE(e_lfanew, 0x3c);

  const peOffset = e_lfanew;
  if (peOffset + 4 <= buffer.length) buffer.write("PE\0\0", peOffset, "ascii");
  const coffOffset = peOffset + 4;
  if (coffOffset + COFF_HEADER_SIZE <= buffer.length) {
    buffer.writeUInt16LE(machine ?? (isPe32Plus ? 0x8664 : 0x014c), coffOffset);
    buffer.writeUInt16LE(numberOfSections, coffOffset + 2);
    buffer.writeUInt32LE(0, coffOffset + 4);
    buffer.writeUInt32LE(0, coffOffset + 8);
    buffer.writeUInt32LE(0, coffOffset + 12);
    buffer.writeUInt16LE(resolvedOptionalSize, coffOffset + 16);
    buffer.writeUInt16LE(0x0022, coffOffset + 18);
  }
  const optionalOffset = coffOffset + COFF_HEADER_SIZE;
  if (optionalOffset + 2 <= buffer.length) buffer.writeUInt16LE(optionalMagic, optionalOffset);
  const subsystemOffset = optionalOffset + SUBSYSTEM_OFFSET_IN_OPTIONAL_HEADER;
  if (subsystemOffset + 2 <= buffer.length) buffer.writeUInt16LE(subsystem, subsystemOffset);
  return buffer;
}

test("PE32+ GUI subsystem (2) parses and passes the Windows GUI assertion", () => {
  const buffer = buildPeFixture({ format: "PE32+", subsystem: IMAGE_SUBSYSTEM_WINDOWS_GUI });
  const parsed = parsePeSubsystem(buffer);
  assert.equal(parsed.format, "PE32+");
  assert.equal(parsed.subsystem, 2);
  assert.equal(parsed.subsystemName, "Windows GUI");
  assert.equal(parsed.machine, 0x8664);
  assert.equal(parsed.numberOfSections, 1);
  assert.equal(parsed.optionalHeaderMagic, OPTIONAL_HEADER_MAGIC_PE32_PLUS);
  assert.equal(parsed.optionalHeaderOffset, DEFAULT_E_LFANEW + 4 + COFF_HEADER_SIZE);

  const asserted = assertWindowsGuiSubsystem(buffer);
  assert.equal(asserted.subsystem, IMAGE_SUBSYSTEM_WINDOWS_GUI);
});

test("PE32 GUI subsystem (2) parses and passes the Windows GUI assertion", () => {
  const buffer = buildPeFixture({ format: "PE32", subsystem: IMAGE_SUBSYSTEM_WINDOWS_GUI });
  const parsed = parsePeSubsystem(buffer);
  assert.equal(parsed.format, "PE32");
  assert.equal(parsed.subsystem, 2);
  assert.equal(parsed.optionalHeaderMagic, OPTIONAL_HEADER_MAGIC_PE32);
  assert.equal(assertWindowsGuiSubsystem(buffer).format, "PE32");
});

test("truncated-to-exact optional header size is accepted", () => {
  const optionalHeaderSize = 240;
  const totalSize = DEFAULT_E_LFANEW + 4 + COFF_HEADER_SIZE + optionalHeaderSize;
  const buffer = buildPeFixture({ format: "PE32+", optionalHeaderSize, totalSize });
  assert.equal(parsePeSubsystem(buffer).subsystem, 2);
});

test("Console subsystem (3) parses but is rejected by the Windows GUI assertion with explicit values", () => {
  for (const format of ["PE32", "PE32+"]) {
    const buffer = buildPeFixture({ format, subsystem: IMAGE_SUBSYSTEM_WINDOWS_CUI });
    const parsed = parsePeSubsystem(buffer);
    assert.equal(parsed.subsystem, 3);
    assert.equal(parsed.subsystemName, "Windows Console");

    assert.throws(
      () => assertWindowsGuiSubsystem(buffer),
      (error) => {
        assert.match(error.message, /subsystem/i);
        assert.match(error.message, /3/);
        assert.match(error.message, /console/i);
        assert.match(error.message, /2/);
        assert.match(error.message, /GUI/i);
        return true;
      },
    );
  }
});

test("any non-GUI subsystem value is rejected by the assertion", () => {
  const buffer = buildPeFixture({ subsystem: 1 });
  const parsed = parsePeSubsystem(buffer);
  assert.equal(parsed.subsystem, 1);
  assert.equal(parsed.subsystemName, "Native");
  assert.throws(
    () => assertWindowsGuiSubsystem(buffer),
    /expected Windows GUI subsystem \(2\).*got 1/,
  );
});

test("malformed or truncated inputs are rejected with descriptive errors", () => {
  assert.throws(() => parsePeSubsystem(null), /Buffer|Uint8Array/);
  assert.throws(() => parsePeSubsystem("MZ"), /Buffer|Uint8Array/);

  assert.throws(() => parsePeSubsystem(Buffer.alloc(16)), /too small|DOS header/i);

  const badDos = buildPeFixture();
  badDos.write("XX", 0, "ascii");
  assert.throws(() => parsePeSubsystem(badDos), /MZ/);

  const hugeLfanew = buildPeFixture();
  hugeLfanew.writeUInt32LE(0xfffffff0, 0x3c);
  assert.throws(() => parsePeSubsystem(hugeLfanew), /e_lfanew/i);

  const zeroLfanew = buildPeFixture();
  zeroLfanew.writeUInt32LE(0, 0x3c);
  assert.throws(() => parsePeSubsystem(zeroLfanew), /e_lfanew/i);

  const badPeSignature = buildPeFixture();
  badPeSignature.write("PE\0\0", DEFAULT_E_LFANEW, "ascii");
  badPeSignature[DEFAULT_E_LFANEW + 3] = 1;
  assert.throws(() => parsePeSubsystem(badPeSignature), /PE\\0\\0|PE signature/i);

  // e_lfanew points near the end so the PE signature fits but the COFF header is cut off.
  const truncatedCoff = buildPeFixture({ totalSize: 0x44, e_lfanew: 0x40 });
  assert.throws(() => parsePeSubsystem(truncatedCoff), /COFF header|truncated/i);

  const tinyOptionalHeader = buildPeFixture({ optionalHeaderSize: 68 });
  assert.throws(() => parsePeSubsystem(tinyOptionalHeader), /optional header size|SizeOfOptionalHeader/i);

  const truncatedOptional = buildPeFixture({
    format: "PE32+",
    optionalHeaderSize: 240,
    totalSize: DEFAULT_E_LFANEW + 4 + COFF_HEADER_SIZE + 100,
  });
  assert.throws(() => parsePeSubsystem(truncatedOptional), /truncated|optional header/i);

  const unknownMagic = buildPeFixture({ magic: 0x999 });
  assert.throws(() => parsePeSubsystem(unknownMagic), /unsupported|magic/i);

  const noSections = buildPeFixture({ numberOfSections: 0 });
  assert.throws(() => parsePeSubsystem(noSections), /section/i);
});
