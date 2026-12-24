/**
 * @file 协议帧词法扫描器辅助：字符类别判定、XML 开标签终点定位与属性解析。
 */

export function isSpaceCode(code) {
  return code === 32 || code === 9 || code === 10 || code === 13;
}

export function isNameStartCode(code) {
  return (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
}

export function isNameCode(code) {
  return code === 45 || code === 46 || code === 58 || code === 95
    || (code >= 48 && code <= 57) || isNameStartCode(code);
}

export function noteWork(scanState, amount) {
  scanState.work += amount;
  return scanState.work > scanState.budget;
}

function findOpenTagEnd(text, pos, scanState) {
  if (scanState?.noTagGt) return -1;
  if (text.indexOf(">", pos + 1) < 0) {
    if (scanState) scanState.noTagGt = true;
    return -1;
  }
  const length = text.length;
  let afterEquals = false;
  for (let index = pos + 1; index < length; index += 1) {
    const code = text.charCodeAt(index);
    if (code === 62) return index;
    if (code === 60) return -1;
    if (code === 61) {
      afterEquals = true;
      continue;
    }
    if (isSpaceCode(code)) continue;
    if (afterEquals && (code === 34 || code === 39)) {
      const isDouble = code === 34;
      if (scanState && (isDouble ? scanState.noDoubleQuote : scanState.noSingleQuote)) return -1;
      const closeQuote = text.indexOf(isDouble ? "\"" : "'", index + 1);
      if (closeQuote < 0) {
        if (scanState) {
          if (isDouble) scanState.noDoubleQuote = true;
          else scanState.noSingleQuote = true;
        }
        return -1;
      }
      if (scanState && noteWork(scanState, closeQuote - index)) return -1;
      index = closeQuote;
      afterEquals = false;
      continue;
    }
    afterEquals = false;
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

export function parseTagToken(text, pos, scanState) {
  let index = pos + 1;
  let isClose = false;
  if (text.charCodeAt(index) === 47) { isClose = true; index += 1; }
  if (!isNameStartCode(text.charCodeAt(index))) return null;
  const nameStart = index;
  while (index < text.length && isNameCode(text.charCodeAt(index))) index += 1;
  const name = text.slice(nameStart, index);
  const gt = findOpenTagEnd(text, pos, scanState);
  if (gt < 0) return null;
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
