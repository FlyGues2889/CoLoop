import { invoke } from "../lib/tauri.js";
import { showError, showSnackbar, showWarning } from "./useSnackbar.js";

/* 诊断包导出：设置页与连接失败页共用。
   RPC 命令 diagnostics_export（契约第 11 节）：参数 root 可选，返回 { path, size }。
   成功后底部居中 Snackbar 展示保存路径；失败走统一错误提示。 */
export async function exportDiagnostics(root) {
  try {
    const res = await invoke("diagnostics_export", { root: root || null });
    const path = res?.path || "";
    if (!path) {
      showWarning("诊断包已生成，但未返回保存路径");
      return null;
    }
    const sizeText = res?.size != null ? `（${formatSize(res.size)}）` : "";
    showSnackbar(`诊断包已导出：${path}${sizeText}`);
    return res;
  } catch (e) {
    showError(e);
    return null;
  }
}

function formatSize(bytes) {
  const n = Number(bytes) || 0;
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
