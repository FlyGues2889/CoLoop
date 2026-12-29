import { reactive } from "vue";
import { initService, retryConnect } from "../lib/service.js";

/* 本地服务桥启动门：connecting / pairing / failed / ready 状态与重试；
   服务未连上时在标题栏以下展示连接中 / 重试 / 配对界面，标题栏始终保留可拖动与操作。 */
export function useAppBoot(proj) {
  const bootGate = reactive({ phase: "connecting", error: "", detail: "" });

  async function bootService() {
    const svc = await initService();
    if (svc.state === "need_pairing") {
      bootGate.phase = "pairing";
      bootGate.error = "";
      bootGate.detail = "";
      return;
    }
    if (svc.state === "failed") {
      bootGate.phase = "failed";
      bootGate.error = svc.lastError;
      bootGate.detail = svc.lastDetail || "";
      return;
    }
    bootGate.phase = "ready";
    bootGate.error = "";
    bootGate.detail = "";
  }

  async function onRetryService() {
    bootGate.phase = "connecting";
    bootGate.error = "";
    bootGate.detail = "";
    const svc = await retryConnect();
    if (svc.state === "need_pairing") {
      bootGate.phase = "pairing";
    } else if (svc.state === "failed") {
      bootGate.phase = "failed";
      bootGate.error = svc.lastError;
      bootGate.detail = svc.lastDetail || "";
    } else {
      bootGate.phase = "ready";
    }
  }

  /* 重连成功后各视图由 composable 自行刷新；这里补一次项目列表与当前项目快照 */
  function onServiceReconnected() {
    proj.refresh().catch(() => {});
  }

  return { bootGate, bootService, onRetryService, onServiceReconnected };
}
