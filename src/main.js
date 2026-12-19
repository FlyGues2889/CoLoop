import { createApp } from "vue";
// 全项目图标统一使用 Material Symbols Rounded 系列；m3e-icon 通过 variant="rounded"（或 rounded-fill）匹配该字体族
import "material-symbols/rounded.css";
import "./m3e.js";
import "./style.css";
import App from "./App.vue";

createApp(App).mount("#app");
