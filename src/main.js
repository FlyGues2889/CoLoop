import { createApp } from "vue";
// 全项目图标统一使用 Material Symbols Rounded：.material-symbols-rounded / .material-symbols-rounded-fill
import "./assets/material-symbols.css";
import "./assets/font.css";
import "./m3e.js";
import "./style.css";
import "./styles/task-ui.css";
import { initTheme } from "./theme.js";
import App from "./App.vue";

initTheme();
createApp(App).mount("#app");
