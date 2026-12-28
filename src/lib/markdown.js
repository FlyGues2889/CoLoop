import { ensureRenderer } from "./markdownRenderer.js";

/* 渲染相关函数按需懒加载 marked / DOMPurify（见 markdownRenderer.js），这里只做异步门面 */
export async function renderMarkdown(src, { links = true } = {}) {
  const r = await ensureRenderer();
  return r.renderMarkdown(src, { links });
}

export async function renderInlineMarkdown(src, { links = true } = {}) {
  const r = await ensureRenderer();
  return r.renderInlineMarkdown(src, { links });
}

export async function renderMarkdownStreaming(src, cache, { links = true } = {}) {
  const r = await ensureRenderer();
  return r.renderMarkdownStreaming(src, cache, { links });
}

function decodeEntities(s) {
  return s.replace(/&[#\w]+;/g, (m) => {
    switch (m) {
      case "&amp;": return "&";
      case "&lt;": return "<";
      case "&gt;": return ">";
      case "&quot;": return '"';
      case "&#39;": return "'";
      default: return m;
    }
  });
}

const plainCache = new Map();

/* 纯文本摘要：不依赖 marked / DOMPurify，仅做轻量 Markdown 去标记，供标题 / 预览等同步场景使用 */
export function markdownToPlain(src) {
  const text = String(src ?? "");
  if (!text.trim()) return "";
  const cached = plainCache.get(text);
  if (cached !== undefined) return cached;
  const out = decodeEntities(
    text
      .replace(/```[\s\S]*?```/g, " ") // 代码围栏
      .replace(/`([^`]+)`/g, "$1") // 行内代码
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "") // 图片
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1") // 链接保留文字
      .replace(/^>\s?/gm, "") // 引用
      .replace(/^\s*[-*+]\s+/gm, "") // 无序列表
      .replace(/^\s*\d+\.\s+/gm, "") // 有序列表
      .replace(/^#{1,6}\s+/gm, "") // 标题
      .replace(/(\*\*|__)([^*_]+)\1/g, "$2") // 粗体
      .replace(/(\*|_)([^*_]+)\1/g, "$2") // 斜体
      .replace(/<[^>]+>/g, "") // 残留 HTML
  )
    .replace(/\s+/g, " ")
    .trim();
  if (plainCache.size >= 400) plainCache.clear();
  plainCache.set(text, out);
  return out;
}
