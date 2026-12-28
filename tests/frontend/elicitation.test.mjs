import { test } from "node:test";
import assert from "node:assert/strict";
import {
  modeLabel,
  kindLabel,
  charLen,
  initialModel,
  fieldOptions,
  validateField,
  validateModel,
  summarizePrompt,
  inputValueOf,
} from "../../src/lib/elicitation.js";

test("modeLabel / kindLabel：已知与未知文案", () => {
  assert.equal(modeLabel("form"), "填写表单");
  assert.equal(modeLabel("url"), "打开链接");
  assert.match(modeLabel("zz"), /未知模式/);
  assert.equal(kindLabel("string"), "文本");
  assert.equal(kindLabel("integer"), "整数");
  assert.equal(kindLabel("multi_select"), "多选");
  assert.equal(kindLabel("weird"), "暂不支持");
});

test("charLen：按字符计数，兼容 emoji 与空值", () => {
  assert.equal(charLen("abc"), 3);
  assert.equal(charLen("你好"), 2);
  assert.equal(charLen(""), 0);
  assert.equal(charLen(null), 0);
});

test("initialModel：按类型生成默认值", () => {
  const form = {
    fields: [
      { name: "flag", kind: "boolean", default: true },
      { name: "picks", kind: "multi_select", default: ["a", 1, "b"] },
      { name: "single", kind: "single_select", default: "x" },
      { name: "num", kind: "number", default: 3.5 },
      { name: "int", kind: "integer" },
      { name: "text", kind: "string", default: "hi" },
    ],
  };
  const model = initialModel(form);
  assert.equal(model.flag, true);
  assert.deepEqual(model.picks, ["a", "b"]);
  assert.equal(model.single, "x");
  assert.equal(model.num, "3.5");
  assert.equal(model.int, "");
  assert.equal(model.text, "hi");
});

test("fieldOptions：映射 value / title / description", () => {
  const opts = fieldOptions({ options: [{ value: "a", title: "甲", description: "说明" }] });
  assert.deepEqual(opts, [{ value: "a", label: "甲", description: "说明" }]);
});

test("validateField：boolean 必须是布尔值", () => {
  const f = { name: "flag", kind: "boolean" };
  assert.equal(validateField(f, true), null);
  assert.match(validateField(f, "yes"), /必须是布尔值/);
});

test("validateField：multi_select 必选 / 选项合法 / 数量上下限", () => {
  const f = {
    name: "picks",
    kind: "multi_select",
    required: true,
    min_items: 1,
    max_items: 2,
    options: [{ value: "a" }, { value: "b" }],
  };
  assert.match(validateField(f, []), /至少选择一项/);
  assert.match(validateField(f, ["c"]), /无效选项/);
  assert.match(validateField(f, ["a", "b", "a"]), /最多选择 2 项/);
  assert.equal(validateField(f, ["a", "b"]), null);
});

test("validateField：single_select 必填且值在范围内", () => {
  const f = { name: "single", kind: "single_select", required: true, options: [{ value: "a" }] };
  assert.match(validateField(f, ""), /必填/);
  assert.match(validateField(f, "b"), /不在可选范围/);
  assert.equal(validateField(f, "a"), null);
});

test("validateField：number / integer 校验数值与范围", () => {
  const num = { name: "num", kind: "number", required: true, minimum: 0, maximum: 10 };
  assert.match(validateField(num, ""), /必填/);
  assert.match(validateField(num, "abc"), /请输入数字/);
  assert.match(validateField(num, "-1"), /不能小于/);
  assert.equal(validateField(num, "3.5"), null);
  const int = { name: "int", kind: "integer" };
  assert.match(validateField(int, "3.5"), /请输入整数/);
  assert.equal(validateField(int, "4"), null);
});

test("validateField：string 必填与长度上下限", () => {
  const f = { name: "text", kind: "string", required: true, min_length: 2, max_length: 5 };
  assert.match(validateField(f, ""), /必填/);
  assert.match(validateField(f, "x"), /至少需要 2 个字/);
  assert.match(validateField(f, "123456"), /最多 5 个字/);
  assert.equal(validateField(f, "hello"), null);
});

test("validateModel：汇总错误并转换 content", () => {
  const form = {
    fields: [
      { name: "flag", kind: "boolean" },
      { name: "num", kind: "integer" },
      { name: "text", kind: "string", required: true },
      { name: "picks", kind: "multi_select", options: [{ value: "a" }] },
    ],
  };
  const ok = validateModel(form, { flag: true, num: "4", text: "hi", picks: ["a"] });
  assert.equal(ok.ok, true);
  assert.deepEqual(ok.errors, {});
  assert.equal(ok.content.flag, true);
  assert.equal(ok.content.num, 4);
  assert.equal(ok.content.text, "hi");
  assert.deepEqual(ok.content.picks, ["a"]);

  const bad = validateModel(form, { flag: "yes", num: "x", text: "", picks: [] });
  assert.equal(bad.ok, false);
  assert.ok(bad.errors.flag);
  assert.ok(bad.errors.num);
  assert.ok(bad.errors.text);
});

test("summarizePrompt：超长截断，空消息回退占位", () => {
  const long = summarizePrompt({ message: "a".repeat(100) }, 30);
  assert.equal(long.length, 31);
  assert.match(long, /…/);
  assert.equal(summarizePrompt({ message: "  " }), "（无说明）");
  assert.equal(summarizePrompt({}), "（无说明）");
});

test("inputValueOf：取 target.value，缺省为空串", () => {
  assert.equal(inputValueOf({ target: { value: "x" } }), "x");
  assert.equal(inputValueOf({}), "");
  assert.equal(inputValueOf(null), "");
});
