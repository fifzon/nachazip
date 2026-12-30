const fs = require('fs');
let code = fs.readFileSync('events.js', 'utf8');

const broken = `  // 路径编辑态：点击输入框或“取消”按钮以外的区域，自动退出编辑、
  // 回到文件夹可点击的路径显示模型，不再处理本次点击。
  if (state.pathEditing) {
    const editUI = target.closest('#path-input, [data-action=`;

const fixed = `  // 路径编辑态：点击输入框或“取消”按钮以外的区域，自动退出编辑、
  // 回到文件夹可点击的路径显示模型，不再处理本次点击。
  if (state.pathEditing) {
    const editUI = target.closest('#path-input, [data-action="cancel-path-edit"]')
    if (!editUI) {
      cancelPathEdit()
      return
    }
  }

  const actionEl = target.closest('[data-action]')
  const action = actionEl?.dataset.action

  // 菜单开合：点击其他位置先收起菜单。
  if (action === 'toggle-menu') {
    const menu = actionEl.dataset.menu
    state.menuOpen = state.menuOpen === menu ? null : menu
    rerender()
    return
  }
  if (state.menuOpen) {
    state.menuOpen = null
    rerender()
    if (!action) return
  }

  if (action) {`;

if (!code.includes(broken)) {
  console.log('Broken pattern not found.');
  const idx = code.indexOf('const editUI = target.closest');
  if (idx >= 0) {
    console.log('Found editUI at:', idx);
    console.log('Context:', JSON.stringify(code.substring(idx, idx + 200)));
  }
} else {
  code = code.replace(broken, fixed);
  fs.writeFileSync('events.js', code);
  console.log('FIXED: replaced broken path-editing block');
}
