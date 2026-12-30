//! 工具栏彩色 SVG 图标（与 GPUI 版一致的渐变配色）。
//!
//! 渐变 ID 均带前缀，避免与页面其他 SVG 冲突。

import { icon } from './icons.js'

const COLOR_TOOLBAR_ICONS = {
  // 打开：金色文件夹 + 蓝色文档
  'folder-open': `<defs>
    <linearGradient id="tbOpenBack" x1="3" y1="5" x2="20" y2="21" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FBBF24"/><stop offset="1" stop-color="#E07B0A"/></linearGradient>
    <linearGradient id="tbOpenFront" x1="3" y1="10" x2="20" y2="21" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FEF08A"/><stop offset="1" stop-color="#F5A70A"/></linearGradient>
    <linearGradient id="tbOpenDoc" x1="9" y1="4" x2="17" y2="12" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FFFFFF"/><stop offset="1" stop-color="#DBEAFE"/></linearGradient>
  </defs>
  <path d="M2.5 7.4c0-1.1.9-2 2-2h4.1c.55 0 1.08.22 1.47.62l1.33 1.38h7.1c1.1 0 2 .9 2 2V12H2.5z" fill="url(#tbOpenBack)"/>
  <rect x="8.3" y="3.8" width="8.2" height="10" rx="1.6" fill="url(#tbOpenDoc)" stroke="#93C5FD" stroke-width="0.9"/>
  <rect x="10.3" y="5.4" width="4.2" height="1.7" rx="0.85" fill="#3B82F6"/>
  <rect x="10.3" y="8" width="4.2" height="1.4" rx="0.7" fill="#93C5FD"/>
  <path d="M2.9 10.9c.1-.62.64-1.1 1.28-1.1h15.64c1.02 0 1.78.94 1.56 1.9l-1.55 6.75c-.18.78-.87 1.35-1.67 1.35H5.22c-1.05 0-1.85-.93-1.68-1.96z" fill="url(#tbOpenFront)"/>
  <path d="M4.7 10.4h14.6" stroke="#FFFBEB" stroke-width="1" stroke-linecap="round" opacity="0.8"/>`,

  // 压缩：蓝色压缩包 + 暖橙色向下箭头
  archive: `<defs>
    <linearGradient id="tbCompressBox" x1="3" y1="13" x2="21" y2="21" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient>
    <linearGradient id="tbCompressRim" x1="3" y1="13" x2="21" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#BFDBFE"/><stop offset="1" stop-color="#60A5FA"/></linearGradient>
    <linearGradient id="tbCompressArrow" x1="12" y1="2.5" x2="12" y2="13" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDBA74"/><stop offset="0.5" stop-color="#FB923C"/><stop offset="1" stop-color="#EA580C"/></linearGradient>
  </defs>
  <rect x="3" y="13.4" width="18" height="7.4" rx="2.3" fill="url(#tbCompressBox)"/>
  <rect x="3" y="13.4" width="18" height="2.6" rx="1.3" fill="url(#tbCompressRim)"/>
  <path d="M10.6 3.7a1.4 1.4 0 0 1 2.8 0V8.3h2.9l-4.3 4.6-4.3-4.6h2.9z" fill="url(#tbCompressArrow)" stroke="#EA580C" stroke-width="0.5" stroke-linejoin="round"/>
  <path d="M6 18.6h3.2" stroke="#DBEAFE" stroke-width="1" stroke-linecap="round" opacity="0.7"/>`,

  // 解压：蓝色压缩包 + 绿色向上箭头
  extract: `<defs>
    <linearGradient id="tbExtractBox" x1="3" y1="13" x2="21" y2="21" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#60A5FA"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient>
    <linearGradient id="tbExtractRim" x1="3" y1="13" x2="21" y2="16" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#BFDBFE"/><stop offset="1" stop-color="#60A5FA"/></linearGradient>
    <linearGradient id="tbExtractArrow" x1="12" y1="2.5" x2="12" y2="13" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#4ADE80"/><stop offset="0.55" stop-color="#22C55E"/><stop offset="1" stop-color="#15803D"/></linearGradient>
  </defs>
  <rect x="3" y="13.4" width="18" height="7.4" rx="2.3" fill="url(#tbExtractBox)"/>
  <rect x="3" y="13.4" width="18" height="2.6" rx="1.3" fill="url(#tbExtractRim)"/>
  <path d="M10.6 11.5a1.4 1.4 0 0 0 2.8 0V7.2h2.9L12 2.5 7.7 7.2h2.9z" fill="url(#tbExtractArrow)" stroke="#15803D" stroke-width="0.5" stroke-linejoin="round"/>
  <path d="M6 18.6h3.2" stroke="#DBEAFE" stroke-width="1" stroke-linecap="round" opacity="0.7"/>`,

  // 校验：蓝色盾牌 + 绿色对勾
  test: `<defs>
    <linearGradient id="tbTestShield" x1="5" y1="2.5" x2="19" y2="20.5" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#38BDF8"/><stop offset="0.55" stop-color="#3B82F6"/><stop offset="1" stop-color="#1D4ED8"/></linearGradient>
    <linearGradient id="tbTestCheck" x1="8" y1="8" x2="16" y2="15" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#86EFAC"/><stop offset="1" stop-color="#16A34A"/></linearGradient>
  </defs>
  <path d="M12 2.3l7.4 2.8v5.4c0 4.2-3 7.9-7.4 9.2-4.4-1.3-7.4-5-7.4-9.2V5.1z" fill="url(#tbTestShield)"/>
  <path d="M12 3.6v15.8c3.5-1.1 6-4.2 6-8V6z" fill="#FFFFFF" opacity="0.18"/>
  <path d="M8.4 11.8l2.5 2.5 4.7-5" fill="none" stroke="#FFFFFF" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" opacity="0.9"/>
  <path d="M8.4 11.8l2.5 2.5 4.7-5" fill="none" stroke="url(#tbTestCheck)" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>`,

  // 修复：青色扳手 + 金色星芒（与 GPUI 彩色图标风格一致）
  repair: `<defs>
    <linearGradient id="tbRepairWrench" x1="4" y1="4" x2="20" y2="20" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#67E8F9"/><stop offset="0.55" stop-color="#06B6D4"/><stop offset="1" stop-color="#0E7490"/></linearGradient>
    <linearGradient id="tbRepairSpark" x1="14" y1="3" x2="21" y2="10" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE68A"/><stop offset="1" stop-color="#F59E0B"/></linearGradient>
  </defs>
  <path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L4 17l3 3 5.3-5.3a4 4 0 0 0 5.4-5.4l-2.4 2.4-2.5-.6-.6-2.5z" fill="url(#tbRepairWrench)" stroke="#0E7490" stroke-width="0.5" stroke-linejoin="round"/>
  <path d="M18.5 2.6l.7 1.9 1.9.7-1.9.7-.7 1.9-.7-1.9-1.9-.7 1.9-.7z" fill="url(#tbRepairSpark)"/>
  <path d="M6.2 17.8l1.6 1.6" stroke="#FFFFFF" stroke-width="1.2" stroke-linecap="round" opacity="0.75"/>`,

  // 删除：红色垃圾桶
  delete: `<defs>
    <linearGradient id="tbDelBin" x1="7" y1="8" x2="17" y2="20" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FCA5A5"/><stop offset="1" stop-color="#DC2626"/></linearGradient>
    <linearGradient id="tbDelLid" x1="6" y1="6" x2="18" y2="6" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FCA5A5"/><stop offset="1" stop-color="#B91C1C"/></linearGradient>
    <linearGradient id="tbDelHandle" x1="12" y1="6" x2="12" y2="9" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FEE2E2"/><stop offset="1" stop-color="#FCA5A5"/></linearGradient>
  </defs>
  <rect x="7" y="8" width="10" height="12" rx="1.5" fill="url(#tbDelBin)"/>
  <rect x="6" y="6" width="12" height="2.5" rx="1.25" fill="url(#tbDelLid)"/>
  <rect x="11.5" y="6" width="1" height="4" rx="0.5" fill="url(#tbDelHandle)"/>
  <path d="M13 14l-2 2M15 14l-2 -2" stroke="#FFFFFF" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>`,

  // 设置：紫色齿轮 + 金色轴心
  settings: `<defs>
    <linearGradient id="tbGearFill" x1="5" y1="4" x2="19" y2="20" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#C4B5FD"/><stop offset="0.5" stop-color="#8B5CF6"/><stop offset="1" stop-color="#5B21B6"/></linearGradient>
    <linearGradient id="tbHubFill" x1="8.6" y1="8.6" x2="15.4" y2="15.4" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#FDE68A"/><stop offset="0.55" stop-color="#FBBF24"/><stop offset="1" stop-color="#F59E0B"/></linearGradient>
  </defs>
  <circle cx="12" cy="12" r="7.2" fill="none" stroke="url(#tbGearFill)" stroke-width="3.6" stroke-dasharray="2.827 2.827" transform="rotate(-11.25 12 12)"/>
  <circle cx="12" cy="12" r="6.9" fill="url(#tbGearFill)"/>
  <circle cx="12" cy="12" r="4.9" fill="#FFFFFF" opacity="0.16"/>
  <circle cx="12" cy="12" r="3.5" fill="url(#tbHubFill)"/>
  <circle cx="12" cy="12" r="1.8" fill="#FFFFFF"/>`,
}

export function colorIcon(name, cls = 'w-[60px] h-[60px]') {
  const body = COLOR_TOOLBAR_ICONS[name]
  if (!body) return icon(name, cls)
  return `<svg class="${cls}" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" aria-hidden="true">${body}</svg>`
}
