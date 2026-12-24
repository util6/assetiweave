/**
 * @file 纯数据驱动的 O(N) 单遍零回溯协议帧词法扫描器。
 * 所有可识别标签、注释标记、Markdown 标题段、方括号指令与未闭合外壳规则都来自声明式 profile；
 * 围栏代码块与行内反引号跨度内的任何协议标记均视为普通用户正文。
 */

const compileCache = new WeakMap();

function stringList(value) {
  if (!Array.isArray(value)) return [];
  return value.filter((entry) => typeof entry === "string" && entry.trim()).map((entry) => entry.trim());
}
function lowerSet(value) {
  return new Set(stringList(value).map((entry) => entry.toLowerCase()));
}
function compileProfile(profile) {
  const source = profile && typeof profile === "object" ? profile : {};
  const cached = compileCache.get(source);
  if (cached) return cached;
  const requestTags = lowerSet(source.requestTags);
  const envelopeTags = lowerSet(source.envelopeTags);
  const systemTags = lowerSet(source.systemTags);
  const unclosedWrapperTags = lowerSet(source.unclosedWrapperTags);
  const dispositionTags = lowerSet(source.tagDispositions && typeof source.tagDispositions === "object"
    ? Object.keys(source.tagDispositions) : []);
  const compiled = {
    requestTags, envelopeTags, systemTags, unclosedWrapperTags, dispositionTags,
    recognized: new Set([...requestTags, ...envelopeTags, ...systemTags, ...unclosedWrapperTags, ...dispositionTags]),
    markdownSectionHeaders: stringList(source.markdownSectionHeaders),
    htmlCommentMarkers: stringList(source.htmlCommentMarkers),
    bracketMarkers: stringList(source.bracketMarkers),
  };
  compileCache.set(source, compiled);
  return compiled;
}
function isSpaceCode(code) {
  return code === 32 || code === 9 || code === 10 || code === 13;
}
function isNameStartCode(code) {
  return (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
}
function isNameCode(code) {
  return code === 45 || code === 46 || code === 58 || code === 95
    || (code >= 48 && code <= 57) || isNameStartCode(code);
}
function countRun(text, pos, expectedCode) {
  let end = pos;
  while (end < text.length && text.charCodeAt(end) === expectedCode) end += 1;
  return end;
}
function fenceAt(text, pos) {
  const code = text.charCodeAt(pos);
  if (code !== 96 && code !== 126) return null;
  const lineStart = text.lastIndexOf("\n", pos - 1) + 1;
  if (pos - lineStart > 3) return null;
  for (let index = lineStart; index < pos; index += 1) {
    if (text.charCodeAt(index) !== 32) return null;
  }
  const runEnd = countRun(text, pos, code);
  if (runEnd - pos < 3) return null;
  const rawLineEnd = text.indexOf("\n", runEnd);
  const lineEnd = rawLineEnd < 0 ? text.length : rawLineEnd;
  if (code === 96 && text.indexOf("`", runEnd) !== -1 && text.indexOf("`", runEnd) < lineEnd) return null;
  return { code, len: runEnd - pos, lineEnd };
}
function skipFence(text, fence) {
  let lineStart = fence.lineEnd < text.length ? fence.lineEnd + 1 : text.length;
  while (lineStart < text.length) {
    const rawLineEnd = text.indexOf("\n", lineStart);
    const lineEnd = rawLineEnd < 0 ? text.length : rawLineEnd;
    let cursor = lineStart;
    let spaces = 0;
    while (cursor < lineEnd && text.charCodeAt(cursor) === 32 && spaces < 4) {
      cursor += 1;
      spaces += 1;
    }
    if (spaces <= 3 && cursor < lineEnd && text.charCodeAt(cursor) === fence.code) {
      const runEnd = countRun(text, cursor, fence.code);
      const tail = text.slice(runEnd, lineEnd);
      if (runEnd - cursor >= fence.len && /^[ \t\r]*$/.test(tail)) return lineEnd;
    }
    if (rawLineEnd < 0) return text.length;
    lineStart = rawLineEnd + 1;
  }
  return text.length;
}
function findInlineCodeEnd(text, pos, failedLengths) {
  const runEnd = countRun(text, pos, 96);
  const len = runEnd - pos;
  if (failedLengths.has(len)) return -1;
  let search = runEnd;
  while (search < text.length) {
    const next = text.indexOf("`", search);
    if (next < 0) break;
    const nextEnd = countRun(text, next, 96);
    if (nextEnd - next === len) return nextEnd;
    search = nextEnd;
  }
  failedLengths.add(len);
  return -1;
}
function findOpenTagEnd(text, pos) {
  let quote = 0;
  for (let index = pos + 1; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    if (quote) {
      if (code === quote) quote = 0;
    } else if (code === 34 || code === 39) {
      quote = code;
    } else if (code === 62) {
      return index;
    }
  }
  return -1;
}
function parseAttributes(content) {
  const attrs = {};
  let index = 0;
  const length = content.length;
  while (index < length) {
    while (index < length && isSpaceCode(content.charCodeAt(index))) index += 1;
    if (index >= length) break;
    const nameStart = index;
    while (index < length) {
      const code = content.charCodeAt(index);
      if (isSpaceCode(code) || code === 61 || code === 47 || code === 62) break;
      index += 1;
    }
    const name = content.slice(nameStart, index);
    if (!name) { index += 1; continue; }
    while (index < length && isSpaceCode(content.charCodeAt(index))) index += 1;
    if (content.charCodeAt(index) !== 61) { attrs[name] = ""; continue; }
    index += 1;
    while (index < length && isSpaceCode(content.charCodeAt(index))) index += 1;
    const quote = content.charCodeAt(index);
    if (quote === 34 || quote === 39) {
      index += 1;
      const valueStart = index;
      while (index < length && content.charCodeAt(index) !== quote) index += 1;
      attrs[name] = content.slice(valueStart, index);
      if (index < length) index += 1;
    } else {
      const valueStart = index;
      while (index < length) {
        const code = content.charCodeAt(index);
        if (isSpaceCode(code) || code === 62) break;
        index += 1;
      }
      attrs[name] = content.slice(valueStart, index);
    }
  }
  return attrs;
}
function parseTagToken(text, pos, scanState) {
  let index = pos + 1;
  let isClose = false;
  if (text.charCodeAt(index) === 47) { isClose = true; index += 1; }
  if (!isNameStartCode(text.charCodeAt(index))) return null;
  const nameStart = index;
  while (index < text.length && isNameCode(text.charCodeAt(index))) index += 1;
  const name = text.slice(nameStart, index);
  const gt = findOpenTagEnd(text, pos);
  if (gt < 0) {
    if (scanState) scanState.noTagGt = true;
    return null;
  }
  let selfClosing = false;
  let slashIndex = gt;
  if (!isClose) {
    let cursor = gt - 1;
    while (cursor > index && isSpaceCode(text.charCodeAt(cursor))) cursor -= 1;
    if (text.charCodeAt(cursor) === 47) { selfClosing = true; slashIndex = cursor; }
  }
  return {
    name, lower: name.toLowerCase(), isClose, selfClosing, openEnd: gt + 1,
    attrs: isClose ? {} : parseAttributes(text.slice(index, slashIndex)),
  };
}
function noteWork(scanState, amount) {
  scanState.work += amount;
  return scanState.work > scanState.budget;
}
function findMatchingTagClose(text, nameLower, from, scanState) {
  let depth = 1;
  let pos = from;
  const length = text.length;
  while (pos < length) {
    const code = text.charCodeAt(pos);
    if (code === 96 || code === 126) {
      const fence = fenceAt(text, pos);
      if (fence) {
        const next = skipFence(text, fence);
        if (noteWork(scanState, next - pos)) return -2;
        pos = next;
        continue;
      }
      if (code === 96) {
        const inlineEnd = findInlineCodeEnd(text, pos, scanState.inlineFailures);
        if (inlineEnd > pos) {
          if (noteWork(scanState, inlineEnd - pos)) return -2;
          pos = inlineEnd;
          continue;
        }
        const runEnd = countRun(text, pos, 96);
        noteWork(scanState, runEnd - pos);
        pos = runEnd;
        continue;
      }
      pos += 1;
      continue;
    }
    if (code === 60) {
      if (text.startsWith("<!--", pos)) {
        const commentEnd = text.indexOf("-->", pos + 4);
        if (commentEnd < 0) return noteWork(scanState, length - pos) ? -2 : null;
        if (noteWork(scanState, commentEnd + 3 - pos)) return -2;
        pos = commentEnd + 3;
        continue;
      }
      const nextCode = text.charCodeAt(pos + 1);
      if (nextCode === 47 || isNameStartCode(nextCode)) {
        const token = parseTagToken(text, pos, scanState);
        if (token) {
          if (noteWork(scanState, token.openEnd - pos)) return -2;
          if (token.lower === nameLower) {
            if (token.isClose) {
              depth -= 1;
              if (depth === 0) return { closeStart: pos, end: token.openEnd };
            } else if (!token.selfClosing) {
              depth += 1;
            }
          }
          pos = token.openEnd;
          continue;
        }
        if (scanState.noTagGt) return noteWork(scanState, length - pos) ? -2 : null;
      }
    }
    pos += 1;
  }
  return null;
}
function bracketMarkerMatches(compiled, inner) {
  const lowered = inner.trim().toLowerCase();
  return compiled.bracketMarkers.find((marker) => {
    const markerLower = marker.toLowerCase();
    return lowered === markerLower
      || (lowered.startsWith(markerLower) && /[\s:,-]/.test(lowered.charAt(markerLower.length)));
  }) ?? null;
}
function findSectionEnd(text, lineEnd, level, compiled, scanState) {
  const length = text.length;
  let pos = lineEnd < length ? lineEnd + 1 : length;
  while (pos < length) {
    const rawLineEnd = text.indexOf("\n", pos);
    const endLine = rawLineEnd < 0 ? length : rawLineEnd;
    let cursor = pos;
    let spaces = 0;
    while (cursor < endLine && text.charCodeAt(cursor) === 32 && spaces < 4) { cursor += 1; spaces += 1; }
    if (spaces <= 3 && cursor < endLine) {
      const first = text.charCodeAt(cursor);
      if (first === 96 || first === 126) {
        const fence = fenceAt(text, cursor);
        if (fence) {
          // 未缩进围栏属于当前 section 正文（跳过内部内容避免误判标题）；
          // 1–3 空格缩进的围栏是 envelope 之外的新段落，直接终止 section。
          if (spaces > 0) return pos;
          const next = skipFence(text, fence);
          if (next >= length) return length;
          pos = next + 1;
          continue;
        }
      }
      if (first === 35) {
        let hashes = 0;
        let probe = cursor;
        while (probe < endLine && text.charCodeAt(probe) === 35) { probe += 1; hashes += 1; }
        // 未缩进的子标题仍属于当前 section 的 Markdown 层级；但 1–3 空格缩进的标题
        // 视为 envelope 之外的新段落（含同级/更高级与任意层级），立即终止 section。
        if (hashes <= 6 && (probe >= endLine || text.charCodeAt(probe) === 32 || text.charCodeAt(probe) === 9)
          && (hashes <= level || spaces > 0)) return pos;
      }
      if (first === 60) {
        if (text.startsWith("<!--", cursor)) return pos;
        const token = parseTagToken(text, cursor, scanState);
        if (token && !token.isClose && compiled.recognized.has(token.lower)) return pos;
      }
      if (first === 91) {
        const close = text.indexOf("]", cursor + 1);
        if (close >= 0 && close < endLine && bracketMarkerMatches(compiled, text.slice(cursor + 1, close))) {
          return pos;
        }
      }
    }
    if (rawLineEnd < 0) break;
    pos = rawLineEnd + 1;
  }
  return length;
}
function pushBlock(blocks, text, fields) {
  blocks.push({
    kind: fields.kind,
    name: fields.name,
    attrs: fields.attrs ?? {},
    start: fields.start,
    end: fields.end,
    raw: text.slice(fields.start, fields.end),
    innerText: fields.innerText,
    closed: fields.closed,
  });
}

/**
 * 单遍扫描协议帧块。
 * @param {string} rawText
 * @param {object} profile
 * @returns {{blocks: Array<{kind:string,name:string,attrs:object,start:number,end:number,raw:string,innerText:string,closed:boolean}>, remainderText: string}}
 */
export function scanProtocolBlocks(rawText, profile) {
  const text = typeof rawText === "string" ? rawText : String(rawText ?? "");
  const length = text.length;
  const compiled = compileProfile(profile);
  const blocks = [];
  const scanState = {
    inlineFailures: new Set(),
    work: 0,
    budget: Math.max(1_000_000, length * 16),
    budgetExceeded: false,
    noTagGt: false,
  };
  let commentsDisabled = false;
  let bracketsDisabled = false;
  let tagParsingDisabled = false;
  let index = 0;

  while (index < length) {
    const code = text.charCodeAt(index);
    if (code === 96 || code === 126) {
      const fence = fenceAt(text, index);
      if (fence) {
        index = skipFence(text, fence);
        continue;
      }
      if (code === 96) {
        const inlineEnd = findInlineCodeEnd(text, index, scanState.inlineFailures);
        if (inlineEnd > index) {
          index = inlineEnd;
          continue;
        }
        index = countRun(text, index, 96);
        continue;
      }
      index += 1;
      continue;
    }
    if (code === 60) {
      if (!commentsDisabled && text.startsWith("<!--", index)) {
        const commentEnd = text.indexOf("-->", index + 4);
        if (commentEnd < 0) {
          commentsDisabled = true;
          index += 4;
          continue;
        }
        const end = commentEnd + 3;
        const body = text.slice(index + 4, commentEnd);
        const loweredBody = body.toLowerCase();
        const matched = compiled.htmlCommentMarkers.find((marker) => loweredBody.includes(marker.toLowerCase()));
        if (matched) {
          pushBlock(blocks, text, {
            kind: "html_comment", name: matched, start: index, end, innerText: body.trim(), closed: true,
          });
        }
        index = end;
        continue;
      }
      if (!tagParsingDisabled) {
        const nextCode = text.charCodeAt(index + 1);
        if (nextCode === 47 || isNameStartCode(nextCode)) {
          const token = parseTagToken(text, index, scanState);
          if (!token) {
            if (scanState.noTagGt) tagParsingDisabled = true;
            index += 1;
            continue;
          }
          if (token.isClose || !compiled.recognized.has(token.lower) || scanState.budgetExceeded) {
            index = token.openEnd;
            continue;
          }
          const kind = compiled.requestTags.has(token.lower) ? "request_tag" : "tag";
          if (token.selfClosing) {
            pushBlock(blocks, text, {
              kind, name: token.name, attrs: token.attrs, start: index, end: token.openEnd, innerText: "", closed: true,
            });
            index = token.openEnd;
            continue;
          }
          const close = findMatchingTagClose(text, token.lower, token.openEnd, scanState);
          if (close && typeof close === "object") {
            pushBlock(blocks, text, {
              kind, name: token.name, attrs: token.attrs, start: index, end: close.end,
              innerText: text.slice(token.openEnd, close.closeStart), closed: true,
            });
            index = close.end;
            continue;
          }
          if (close === -2) {
            scanState.budgetExceeded = true;
            index = token.openEnd;
            continue;
          }
          if (compiled.unclosedWrapperTags.has(token.lower)) {
            pushBlock(blocks, text, {
              kind, name: token.name, attrs: token.attrs, start: index, end: length,
              innerText: text.slice(token.openEnd), closed: false,
            });
            index = length;
            continue;
          }
          index = token.openEnd;
          continue;
        }
      }
      index += 1;
      continue;
    }
    if (code === 35 && compiled.markdownSectionHeaders.length > 0) {
      const lineStart = text.lastIndexOf("\n", index - 1) + 1;
      let onlyIndent = true;
      for (let cursor = lineStart; cursor < index; cursor += 1) {
        if (text.charCodeAt(cursor) !== 32) {
          onlyIndent = false;
          break;
        }
      }
      if (onlyIndent && index - lineStart <= 3) {
        let hashes = 0;
        let probe = index;
        while (probe < length && text.charCodeAt(probe) === 35) {
          probe += 1;
          hashes += 1;
        }
        if (hashes >= 1 && hashes <= 6
          && (probe >= length || text.charCodeAt(probe) === 32 || text.charCodeAt(probe) === 9)) {
          const rawLineEnd = text.indexOf("\n", probe);
          const lineEnd = rawLineEnd < 0 ? length : rawLineEnd;
          const headingLine = text.slice(lineStart, lineEnd).toLowerCase();
          const matched = compiled.markdownSectionHeaders.find((marker) => headingLine.includes(marker.toLowerCase()));
          if (matched) {
            const end = findSectionEnd(text, lineEnd, hashes, compiled, scanState);
            const innerStart = lineEnd < length ? lineEnd + 1 : length;
            pushBlock(blocks, text, {
              kind: "markdown_section", name: matched, start: lineStart, end,
              innerText: text.slice(innerStart, end).trim(), closed: true,
            });
            index = end;
            continue;
          }
          index = probe;
          continue;
        }
      }
      index += 1;
      continue;
    }
    if (code === 91 && !bracketsDisabled && compiled.bracketMarkers.length > 0) {
      const close = text.indexOf("]", index + 1);
      if (close < 0) {
        bracketsDisabled = true;
        index += 1;
        continue;
      }
      const inner = text.slice(index + 1, close).trim();
      const matched = bracketMarkerMatches(compiled, inner);
      if (matched) {
        pushBlock(blocks, text, {
          kind: "bracket", name: matched, start: index, end: close + 1, innerText: inner, closed: true,
        });
      }
      index = close + 1;
      continue;
    }
    index += 1;
  }

  let remainderText = "";
  let cursor = 0;
  for (const block of blocks) {
    if (block.start > cursor) remainderText += text.slice(cursor, block.start);
    cursor = block.end;
  }
  if (cursor < length) remainderText += text.slice(cursor);
  return { blocks, remainderText };
}
