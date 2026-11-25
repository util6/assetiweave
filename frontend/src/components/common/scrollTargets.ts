/**
 * 主滚动面板标记属性。页面根节点上通常挂捕获阶段的滚动监听，用来驱动可折叠页头；
 * 但侧边栏等次级溢出容器也会冒泡到同一监听，必须靠这个标记把它们排除在外。
 */
export const PRIMARY_SCROLL_TARGET_ATTRIBUTE = "data-collapsible-scroll";

/**
 * 只有主滚动面板可以驱动可折叠页头。仅当事件目标带主滚动标记时返回 true，
 * 让捕获处理器可以安全忽略次级容器的滚动。
 */
export function isPrimaryScrollTarget(
  target: EventTarget | null,
): target is HTMLElement {
  return (
    target instanceof HTMLElement &&
    target.hasAttribute(PRIMARY_SCROLL_TARGET_ATTRIBUTE)
  );
}
