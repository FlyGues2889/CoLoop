<script setup>
import { ref, watch, onBeforeUnmount } from "vue";
import { openUrl } from "../lib/platform.js";
import { ensureRenderer } from "../lib/markdownRenderer.js";

const props = defineProps({
  source: { type: String, default: "" },
  streaming: { type: Boolean, default: false },
  inline: { type: Boolean, default: false },
  links: { type: Boolean, default: true },
});

const rootEl = ref(null);
const html = ref("");
let timer = null;
let lastAt = 0;
let cache = [];
let cacheLinks = true;
let renderToken = 0;

async function renderNow() {
  const token = ++renderToken;
  const r = await ensureRenderer();
  if (token !== renderToken) return;
  const src = String(props.source ?? "");
  let rendered;
  if (props.streaming) {
    if (cacheLinks !== props.links) {
      cache = [];
      cacheLinks = props.links;
    }
    rendered = r.renderMarkdownStreaming(src, cache, { links: props.links });
  } else {
    cache = [];
    rendered = props.inline
      ? r.renderInlineMarkdown(src, { links: props.links })
      : r.renderMarkdown(src, { links: props.links });
  }
  if (token !== renderToken) return;
  html.value = rendered;
}

function schedule() {
  if (!props.streaming) {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    void renderNow();
    return;
  }
  if (timer) return;
  const wait = Math.max(0, 60 - (Date.now() - lastAt));
  if (wait === 0) {
    lastAt = Date.now();
    void renderNow();
    return;
  }
  timer = setTimeout(() => {
    timer = null;
    lastAt = Date.now();
    void renderNow();
  }, wait);
}

watch(() => [props.source, props.streaming, props.links], schedule, { immediate: true });

onBeforeUnmount(() => {
  if (timer) clearTimeout(timer);
  renderToken++;
});

async function onLinkClick(e) {
  const a = e.target?.closest?.("a");
  if (!a || !rootEl.value?.contains(a)) return;
  e.preventDefault();
  e.stopPropagation();
  const href = (a.getAttribute("href") || "").trim();
  if (!/^(https?:|mailto:)/i.test(href)) return;
  try {
    await openUrl(href);
  } catch (_) {
    window.open(href, "_blank", "noopener,noreferrer");
  }
}
</script>

<template>
  <span
    v-if="inline"
    ref="rootEl"
    class="md-body md-inline"
    v-html="html"
    @click="onLinkClick"
  ></span>
  <div
    v-else
    ref="rootEl"
    class="md-body"
    v-html="html"
    @click="onLinkClick"
  ></div>
</template>

<style scoped>
.md-body {
  min-width: 0;
  max-width: 100%;
  overflow-wrap: anywhere;
  word-break: break-word;
  user-select: text;
}

.md-body :deep(:first-child) {
  margin-top: 0;
}

.md-body :deep(p),
.md-body :deep(ul),
.md-body :deep(ol),
.md-body :deep(blockquote),
.md-body :deep(pre),
.md-body :deep(table) {
  margin: 0 0 8px;
}

.md-body :deep(p:last-child),
.md-body :deep(ul:last-child),
.md-body :deep(ol:last-child),
.md-body :deep(blockquote:last-child),
.md-body :deep(pre:last-child),
.md-body :deep(table:last-child) {
  margin-bottom: 0;
}

.md-body :deep(h1),
.md-body :deep(h2),
.md-body :deep(h3),
.md-body :deep(h4),
.md-body :deep(h5),
.md-body :deep(h6) {
  margin: 12px 0 6px;
  font-weight: 600;
  line-height: 1.35;
}

.md-body :deep(h1) {
  font-size: 1.45em;
}

.md-body :deep(h2) {
  font-size: 1.28em;
}

.md-body :deep(h3) {
  font-size: 1.12em;
}

.md-body :deep(h4),
.md-body :deep(h5),
.md-body :deep(h6) {
  font-size: 1em;
}

.md-body :deep(ul),
.md-body :deep(ol) {
  padding-left: 1.45em;
}

.md-body :deep(li) {
  margin: 2px 0;
}

.md-body :deep(li > p) {
  margin: 0;
}

.md-body :deep(li:has(> input[type="checkbox"])) {
  list-style: none;
  margin-left: -1.25em;
}

.md-body :deep(input[type="checkbox"]) {
  margin: 0 6px 0 0;
  vertical-align: -1px;
  accent-color: var(--primary);
}

.md-body :deep(strong) {
  font-weight: 600;
}

.md-body :deep(del) {
  color: var(--on-surface-variant);
}

.md-body :deep(a) {
  color: var(--primary);
  text-decoration: underline;
  text-underline-offset: 2px;
  cursor: pointer;
}

.md-body :deep(a:hover) {
  text-decoration-thickness: 2px;
}

.md-body :deep(code) {
  padding: 1px 5px;
  border-radius: 5px;
  background: color-mix(in srgb, var(--on-surface) 8%, transparent);
  font-family: var(--font-mono);
  font-size: 0.92em;
}

.md-body :deep(pre) {
  max-width: 100%;
  padding: 10px 12px;
  border-radius: var(--r-md);
  background: var(--surface-container);
  line-height: 1.5;
  overflow-x: auto;
}

.md-body :deep(pre code) {
  padding: 0;
  border-radius: 0;
  background: transparent;
  white-space: pre;
}

.md-body :deep(blockquote) {
  padding: 2px 0 2px 10px;
  border-left: 3px solid var(--outline-variant);
  color: var(--on-surface-variant);
}

.md-body :deep(blockquote > :last-child) {
  margin-bottom: 0;
}

.md-body :deep(table) {
  display: block;
  max-width: 100%;
  overflow-x: auto;
  border-collapse: collapse;
}

.md-body :deep(th),
.md-body :deep(td) {
  padding: 5px 10px;
  border: 1px solid var(--outline-variant);
  text-align: left;
}

.md-body :deep(th) {
  background: var(--surface-container);
  font-weight: 600;
}

.md-body :deep(hr) {
  margin: 10px 0;
  border: none;
  border-top: 1px solid var(--outline-variant);
}

.md-body.md-inline {
  display: inline;
}

.md-body.md-inline :deep(p) {
  display: inline;
  margin: 0;
}

.md-body.md-inline :deep(p + p)::before {
  content: " ";
}

.md-body.md-inline :deep(h1),
.md-body.md-inline :deep(h2),
.md-body.md-inline :deep(h3),
.md-body.md-inline :deep(h4),
.md-body.md-inline :deep(h5),
.md-body.md-inline :deep(h6) {
  display: inline;
  margin: 0;
  font-size: inherit;
}

.md-body.md-inline :deep(ul),
.md-body.md-inline :deep(ol),
.md-body.md-inline :deep(pre),
.md-body.md-inline :deep(table),
.md-body.md-inline :deep(blockquote) {
  display: inline-block;
  max-width: 100%;
  margin: 0;
  vertical-align: top;
  text-align: left;
}
</style>