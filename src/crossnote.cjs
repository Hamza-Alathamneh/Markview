// Crossnote bridge. One JSON request on stdin, one JSON response on stdout.
// Source text is supplied in memory; rendering never saves the user's document.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const readline = require('node:readline');
const { pathToFileURL } = require('node:url');
const root = process.argv[1];
const { Notebook, setBuildDirectory, defaultConfig, loadHTML } = require(path.join(root, 'engine.cjs'));

const assets = fs.realpathSync(path.join(root, 'assets'));
setBuildDirectory(assets);

// Crossnote reads theme CSS via the same filesystem as Markdown imports.
// Give only the export pass access to bundled styles, without changing the
// cached parser's filesystem or allowing front matter to select arbitrary files.
function exportTemplate(engine, body, config) {
  const exporter = Object.create(engine);
  exporter.fs = {
    ...engine.fs,
    async readFile(file) {
      const real = await fs.promises.realpath(file);
      const relative = path.relative(assets, real).split(path.sep).join('/');
      if (!relative.endsWith('.css') ||
          !(relative.startsWith('styles/') || relative.startsWith('dependencies/reveal/css/'))) {
        throw new Error('Expected bundled preview stylesheet');
      }
      return fs.promises.readFile(real, 'utf8');
    },
  };
  return exporter.generateHTMLTemplateForExport(body, config, {
    offline: true, isForPrint: false, isForPrince: false, embedLocalImages: false,
  });
}

function toFileHref(localPath, suffix = '') {
  if (/^[a-zA-Z]:[\\/]/.test(localPath) && process.platform !== 'win32') {
    return 'file:///' + encodeURI(localPath.replace(/\\/g, '/')) + suffix;
  }
  return pathToFileURL(localPath).href + suffix;
}

function resolveMediaSrc(src, docDir, docBaseUrl) {
  if (!src) return src;
  const trimmed = src.trim();
  if (/^(?:https?:|data:|blob:)/i.test(trimmed)) return trimmed;

  if (trimmed.startsWith(docBaseUrl)) {
    const tail = trimmed.slice(docBaseUrl.length);
    const match = tail.match(/^([^?#]*)(.*)$/);
    const rawPath = match ? match[1] : tail;
    const suffix = match ? match[2] : '';
    let rel;
    try {
      rel = decodeURIComponent(rawPath);
    } catch {
      rel = rawPath;
    }
    if (rel.startsWith('~/') || rel.startsWith('~\\')) {
      return toFileHref(path.join(os.homedir(), rel.slice(2)), suffix);
    }
    if (/^[a-zA-Z]:[\\/]/.test(rel)) {
      return toFileHref(rel, suffix);
    }
    if (!fs.existsSync(path.join(docDir, rel))) {
      if (rel.startsWith('/') && fs.existsSync(rel)) {
        return toFileHref(rel, suffix);
      }
      if (path.sep === '/' && fs.existsSync('/' + rel)) {
        return toFileHref('/' + rel, suffix);
      }
    }
    return trimmed;
  }

  if (/^file:\/\//i.test(trimmed)) {
    // Crossnote lowercases the drive in relative links. Give all three link
    // forms the same asset URL without changing the rest of the filename.
    return process.platform === 'win32'
      ? trimmed.replace(/^file:\/\/\/[a-z]:/i, prefix => 'file:///' + prefix.slice(-2).toUpperCase())
      : trimmed;
  }
  const match = trimmed.match(/^([^?#]*)(.*)$/);
  const rawPath = match ? match[1] : trimmed;
  const suffix = match ? match[2] : '';
  if (rawPath.startsWith('~/') || rawPath.startsWith('~\\')) {
    return toFileHref(path.join(os.homedir(), rawPath.slice(2)), suffix);
  }
  if (/^[a-zA-Z]:[\\/]/.test(rawPath)) {
    // Crossnote can already have encoded spaces in a drive-letter path.
    let drivePath = rawPath;
    try { drivePath = decodeURIComponent(rawPath); } catch {}
    return toFileHref(drivePath, suffix);
  }
  if (path.isAbsolute(rawPath)) {
    return toFileHref(rawPath, suffix);
  }
  return toFileHref(path.resolve(docDir, rawPath), suffix);
}

const notebookCache = new Map();

async function getNotebook(docDir, light) {
  const key = `${docDir}\0${light ? 'L' : 'D'}`;
  const cached = notebookCache.get(key);
  if (cached) {
    notebookCache.delete(key);
    notebookCache.set(key, cached);
    return cached;
  }
  const notebook = new Notebook();
  // Keep preview configuration independent of executable workspace config files.
  notebook.initConfig = async (config) => { notebook.config = { ...defaultConfig(), ...config }; };
  // Export rendering creates another parser; apply the local-file policy to each parser.
  const initMarkdownIt = notebook.initMarkdownIt.bind(notebook);
  notebook.initMarkdownIt = options => {
    const parser = initMarkdownIt(options);
    const validateLink = parser.validateLink.bind(parser);
    parser.validateLink = href => /^file:\/\/(?:\/|localhost\/)/i.test(href.trim()) || validateLink(href);
    return parser;
  };
  // Crossnote parses this as a URI. A raw Windows drive letter becomes a scheme
  // and makes imports resolve on the worker's current drive.
  await notebook.init({ notebookPath: pathToFileURL(docDir).href, config: {
    previewTheme: light ? 'github-light.css' : 'github-dark.css',
    codeBlockTheme: light ? 'github.css' : 'github-dark.css',
    mathRenderingOption: 'KaTeX',
    enableExtendedTableSyntax: true,
    enableCriticMarkupSyntax: true,
    enableScriptExecution: false,
    plantumlServer: '', krokiServer: '', webSequenceDiagramsServer: '',
    mermaidConfig: { startOnLoad: false, securityLevel: 'strict', theme: light ? 'default' : 'dark' },
  }});
  // Keep nested text imports inside this notebook, including through symlinks.
  const root = fs.realpathSync(docDir);
  const localPath = file => {
    const real = fs.realpathSync(file);
    const rel = path.relative(root, real);
    if (rel === '..' || rel.startsWith('..' + path.sep) || path.isAbsolute(rel)) {
      throw new Error('Import outside the document folder');
    }
    return real;
  };
  const denied = async () => { throw new Error('Preview filesystem is read-only'); };
  notebook.fs = {
    readFile: async (file, encoding = 'utf8') => {
      const real = localPath(file);
      const stat = await fs.promises.stat(real);
      if (!stat.isFile() || stat.size > 5 * 1024 * 1024) throw new Error('Import too large or invalid');
      return fs.promises.readFile(real, encoding);
    },
    exists: async file => { try { localPath(file); return true; } catch { return false; } },
    stat: async file => fs.promises.stat(localPath(file)),
    readdir: async file => fs.promises.readdir(localPath(file)),
    writeFile: denied, mkdir: denied, unlink: denied,
  };
  if (notebookCache.size >= 6) {
    const oldest = notebookCache.keys().next().value;
    notebookCache.delete(oldest);
  }
  notebookCache.set(key, notebook);
  return notebook;
}

async function render(request) {
  const filename = path.resolve(request.filename);
  const docDir = path.dirname(filename);
  const docBaseUrl = pathToFileURL(docDir + path.sep).href;
  const light = request.theme === 'light';
  const notebook = await getNotebook(docDir, light);
  // Keep a bounded per-directory engine cache as users browse many notes.
  const engines = notebook.getNoteMarkdownEngines();
  const name = path.basename(filename);
  if (!engines[name] && Object.keys(engines).length >= 8) {
    delete engines[Object.keys(engines)[0]];
  }
  const engine = notebook.getNoteMarkdownEngine(name);
  // Imports can include nested files and CSS. Re-read them on each explicit preview
  // rather than assuming the unchanged top-level source means unchanged dependencies.
  if ((request.markdown || '').includes('@import')) engine.clearCaches();
  // Crossnote treats an empty string as a request to read the file from disk.
  const result = await engine.parseMD(request.markdown || '\n', {
    useRelativeFilePath: false, hideFrontMatter: true, isForPreview: false,
    runAllCodeChunks: false, triggeredBySave: false,
  });
  const dom = loadHTML(result.html);
  dom('script, iframe, object, embed, base, meta, link').remove();
  dom('*').each((_, element) => {
    for (const name of Object.keys(element.attribs || {})) {
      if (/^on/i.test(name) || name === 'srcdoc') dom(element).removeAttr(name);
    }
  });
  dom('img[src], video[src], audio[src], source[src]').each((_, element) => {
    const src = dom(element).attr('src');
    const resolved = resolveMediaSrc(src, docDir, docBaseUrl);
    if (resolved !== src) dom(element).attr('src', resolved);
  });
  dom('a[href]').each((_, element) => {
    const href = dom(element).attr('href');
    if (!href || /^(?:https?:|mailto:|tel:|#)/i.test(href)) return;
    const resolved = resolveMediaSrc(href, docDir, docBaseUrl);
    if (resolved !== href) dom(element).attr('href', resolved);
  });
  const body = (dom('head').html() || '') + (dom('body').html() || '');
  return exportTemplate(engine, body, result.yamlConfig);
}

globalThis.fetch = async () => { throw new Error('Remote preview imports are disabled'); };
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
(async () => {
  for await (const line of rl) {
    if (!line.trim()) continue;
    let id = 0;
    try {
      const req = JSON.parse(line);
      id = req.id || 0;
      const html = await render(req);
      process.stdout.write(JSON.stringify({ id, html }) + '\n');
    } catch (error) {
      process.stdout.write(JSON.stringify({ id, error: String(error.message || error) }) + '\n');
    }
  }
})();
