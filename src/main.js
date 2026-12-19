import { createApp } from "vue";
// m3e-icon 默认 variant 是 outlined，字体族名必须是 "Material Symbols Outlined"，否则图标会退化成字面文本
import "material-symbols/outlined.css";
import "./m3e.js";
import "./style.css";
import App from "./App.vue";

createApp(App).mount("#app");
