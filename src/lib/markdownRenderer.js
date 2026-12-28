/* Markdown 渲染器：marked 与 DOMPurify 体积较大，首屏不静态引入，
   首次实际渲染 Markdown 时才动态加载并缓存单例。仅 MarkdownView 消费。 */

let rendererPromise = null;

const FORBID_TAGS = [
  "style", "link", "meta", "base", "iframe", "frame", "object", "embed", "form",
  "textarea", "select", "option", "button", "img", "picture", "video", "audio",
  "source", "track", "svg", "math",
];

const BASE_CONFIG = {
  FORBID_TAGS,
  FORBID_ATTR: ["style", "srcset"],
  ALLOW_DATA_ATTR: false,
};

const CONFIG = {
  links: BASE_CONFIG,
  noLinks: { ...BASE_CONFIG, FORBID_TAGS: [...FORBID_TAGS, "a"] },
};

function splitBlocks(text) {
  const lines = text.split("\n");
  const blocks = [];
  let cur = [];
  let fence = null;
  for (const line of lines) {
    const m = line.match(/^\s{0,3}(`{3,}|~{3,})(.*)$/);
    if (m) {
      if (!fence) {
        fence = { ch: m[1][0], len: m[1].length };
      } else if (m[1][0] === fence.ch && m[1].length >= fence.len && !m[2].trim()) {
        fence = null;
      }
    }
    if (!fence && !line.trim()) {
      if (cur.length) {
        blocks.push(cur.join("\n"));
        cur = [];
      }
    } else {
      cur.push(line);
    }
  }
  if (cur.length) blocks.push(cur.join("\n"));
  return { blocks, openFence: fence };
}

function closeFence(block, fence) {
  if (!fence) return block;
  return `${block}\n${fence.ch.repeat(fence.len)}`;
}

async function loadRenderer() {
  const [markedMod, purifyMod] = await Promise.all([
    import("./vendor/marked.esm.js"),
    import("./vendor/purify.es.mjs"),
  ]);
  const md = new markedMod.Marked({ gfm: true, breaks: true });
  const DOMPurify = purifyMod.default ?? purifyMod;

  function sanitize(html, links) {
    return DOMPurify.sanitize(html, links ? CONFIG.links : CONFIG.noLinks);
  }

  function renderMarkdown(src, { links = true } = {}) {
    const text = String(src ?? "").replace(/\r\n?/g, "\n");
    if (!text.trim()) return "";
    return sanitize(md.parse(text), links);
  }

  function renderInlineMarkdown(src, { links = true } = {}) {
    const html = renderMarkdown(src, { links });
    if (!html) return "";
    const tpl = document.createElement("template");
    tpl.innerHTML = html;
    const nodes = [...tpl.content.childNodes].filter(
      (n) => n.nodeType !== 3 || n.textContent.trim()
    );
    if (nodes.length === 1 && nodes[0].nodeType === 1 && nodes[0].tagName === "P") {
      return nodes[0].innerHTML;
    }
    return html;
  }

  function renderMarkdownStreaming(src, cache, { links = true } = {}) {
    const text = String(src ?? "").replace(/\r\n?/g, "\n");
    if (!text.trim()) {
      cache.length = 0;
      return "";
    }
    const { blocks, openFence } = splitBlocks(text);
    let html = "";
    for (let i = 0; i < blocks.length; i++) {
      const isLast = i === blocks.length - 1;
      const raw = isLast ? closeFence(blocks[i], openFence) : blocks[i];
      let entry = cache[i];
      if (!entry || entry.raw !== raw) {
        entry = { raw, html: renderMarkdown(raw, { links }) };
      }
      cache[i] = entry;
      html += entry.html;
    }
    cache.length = blocks.length;
    return html;
  }

  return { renderMarkdown, renderInlineMarkdown, renderMarkdownStreaming };
}

export function ensureRenderer() {
  if (!rendererPromise) rendererPromise = loadRenderer();
  return rendererPromise;
}
