/* 任务页内部上下文：TasksView 组装全部状态与操作，子组件按需 inject 解构（保持 ref 引用不丢响应式） */
export const TASK_PAGE = Symbol("coloop.task-page");
