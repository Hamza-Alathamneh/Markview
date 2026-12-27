// Keep one canonical document. Only the native textarea and its matching
// syntax layer see the shortened text. Nothing is recovered by matching “…”
// in user input, since real documents can also contain that character.
function createFoldView(editor, layer, gutter, onToggle, canToggle) {
  let source = '', view = '', ranges = [], shown = [], markers = [];
  let frame;
  function toSource(pos) {
    let delta = 0;
    for (const r of shown) {
      if (pos <= r.at) break;
      delta = r.to - r.at - 1;
    }
    return pos + delta;
  }
  function toView(pos) {
    let delta = 0;
    for (const r of shown) {
      if (pos <= r.from) break;
      if (pos < r.to) return r.at;
      delta = r.to - r.at - 1;
    }
    return pos - delta;
  }
  const selection = () => [toSource(editor.selectionStart), toSource(editor.selectionEnd), editor.selectionDirection];
  function select(start, end, direction) {
    editor.setSelectionRange(toView(start), toView(end), direction);
  }
  function project() {
    let hidden = 0, last = 0, lastRow = -1, skipped = 0;
    const parts = [];
    shown = [];
    markers = [];
    for (const r of ranges) {
      if (r.start < last) continue;
      r.row = r.line - hidden;
      if (r.row !== lastRow) markers.push(r);
      else if (r.closed && !markers.at(-1).closed) markers[markers.length-1] = r;
      lastRow = r.row;
      if (!r.closed) continue;
      parts.push(source.slice(last, r.from));
      r.at = r.from - skipped;
      skipped += r.to - r.from - 1;
      parts.push('…');
      shown.push(r);
      last = r.to;
      hidden += r.last - r.line;
    }
    parts.push(source.slice(last));
    view = parts.join('');
    schedulePaint();
  }
  function display(sel) {
    const top = editor.scrollTop;
    if (editor.value !== view) editor.value = view;
    select(...sel);
    editor.scrollTop = top;
  }
  function refresh(next) {
    const sel = selection();
    const closed = new Map(ranges.filter(r => r.closed).map(r => [r.start, r.end]));
    ranges = next;
    for (const r of ranges) r.closed = closed.get(r.start) === r.end;
    const old = view;
    project();
    if (old !== view) {
      display(sel);
      onToggle();
    }
  }
  function reset(text, next = []) {
    source = view = editor.value = text;
    ranges = next;
    project();
  }
  function reveal(start, end) {
    if (!shown.some(r => start < r.to && end > r.from)) return;
    const sel = selection();
    for (const r of ranges) if (start < r.to && end > r.from) r.closed = false;
    project();
    display(sel);
    onToggle();
  }
  function edit(start, end, added) {
    const removed = source.slice(start,end);
    source = source.slice(0,start) + added + source.slice(end);
    const delta = added.length - (end-start);
    const lines = added.split('\n').length - removed.split('\n').length;
    // Keep unrelated folds (including nested folds) stable during typing.
    ranges = ranges.filter(r => {
      if (r.end <= start) return true;
      if (r.start >= end) {
        r.start += delta; r.end += delta; r.from += delta; r.to += delta;
        r.line += lines; r.last += lines;
        return true;
      }
      if (r.closed || start <= r.from || end >= r.to) return false;
      r.end += delta; r.to += delta; r.last += lines;
      return r.last > r.line;
    });
    project();
  }
  function input(before) {
    const next = editor.value;
    if (!ranges.length) {
      source = view = next;
      return;
    }
    let a = 0, b = view.length, c = next.length;
    // Never slide the diff into an adjacent identical folded placeholder.
    const limit = Math.min(before ? toView(before[0]) : b,editor.selectionStart,b,c);
    while (a < limit && view[a] === next[a]) a++;
    const right = before ? toView(before[1]) : a;
    while (b > right && c > a && view[b-1] === next[c-1]) { b--; c--; }
    const start = toSource(a), end = toSource(b);
    const inserted = next.slice(a,c);
    edit(start,end,inserted);
    if (view !== next) display([start+inserted.length,start+inserted.length]);
  }
  function replace(start,end,text) {
    edit(start,end,text);
    display([start+text.length,start+text.length]);
  }
  function highlights(lines) {
    if (!shown.length) return lines;
    const result = [];
    const visible = view.split('\n');
    let i = 0;
    for (const r of shown) {
      while (i < r.line) result.push(lines[i++]);
      const row = visible[r.row];
      const safe = row.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
      result[r.row] = '<span class="fold-summary">' + safe + '</span>';
      i = r.last + 1;
    }
    return result.concat(lines.slice(i));
  }
  function guardEdit(kind) {
    if (!shown.length) return false;
    const [start,end] = selection();
    if (start !== end) {
      const partial = shown.some(r => start < r.end && end > r.start &&
        (start > r.start || end < r.end));
      if (partial) reveal(start,end);
      return partial;
    }
    const back = kind.endsWith('Backward'), forward = kind.endsWith('Forward');
    const hit = shown.find(r => (start > r.start && start < r.end) ||
      (back && start === r.end) || (forward && start === r.start));
    if (!hit) return false;
    reveal(hit.from+1,hit.from+1);
    return back || forward;
  }
  function toggle(r) {
    if (!canToggle() || !markers.includes(r)) return;
    const sel = selection();
    r.closed = !r.closed;
    project();
    display(sel);
    onToggle();
  }
  function paint() {
    frame = null;
    const fragment = document.createDocumentFragment();
    const rows = layer.children;
    if (markers.length && layer.clientHeight) {
      const top = layer.scrollTop, bottom = top + layer.clientHeight;
      const style = getComputedStyle(layer);
      const pad = parseFloat(style.paddingLeft), height = parseFloat(style.lineHeight);
      const center = parseFloat(style.fontSize)*0.58;
      let lo = 0, hi = markers.length;
      while (lo < hi) {
        const mid = (lo+hi) >> 1;
        if (rows[markers[mid].row]?.offsetTop + height < top) lo = mid+1;
        else hi = mid;
      }
      for (let n=lo; n<markers.length; n++) {
        const r = markers[n], row = rows[r.row];
        if (!row || row.offsetTop > bottom) break;
        const button = document.createElement('button');
        button.type = 'button';
        button.setAttribute('aria-expanded',String(!r.closed));
        button.title = (r.closed ? 'Expand ' : 'Collapse ') + r.label + ' (' + (r.last-r.line+1) + ' lines)';
        button.setAttribute('aria-label',button.title);
        button.style.left = Math.max(0,pad-25) + 'px';
        button.style.top = row.offsetTop - top + center + 'px';
        button.style.height = Math.min(23,height) + 'px';
        button.onmousedown = e => e.preventDefault();
        button.onclick = () => toggle(r);
        fragment.append(button);
      }
    }
    gutter.replaceChildren(fragment);
  }
  function schedulePaint() {
    if (frame == null && (markers.length || gutter.childElementCount)) frame = requestAnimationFrame(paint);
  }
  return {get text(){return source;}, selection, select, reset, refresh, reveal, replace, input,
          highlights, schedulePaint, toSource, guardEdit};
}
