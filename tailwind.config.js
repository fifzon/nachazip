/** @type {import('tailwindcss').Config} */
const v = (name) => `rgb(var(${name}) / <alpha-value>)`

export default {
  content: [
    './index.html',
    './src/**/*.{html,js,css}',
  ],
  theme: {
    extend: {
      colors: {
        // 语义色（跟随主题 CSS 变量）
        base: v('--c-bg'),
        surface: v('--c-surface'),
        bar: v('--c-bar'),
        panel: v('--c-panel'),
        hover: v('--c-hover'),
        active: v('--c-active'),
        selected: v('--c-selected'),
        line: v('--c-border'),
        fg: v('--c-text'),
        muted: v('--c-muted'),
        accent: {
          DEFAULT: v('--c-accent'),
          hover: v('--c-accent-hover'),
          soft: v('--c-accent-soft'),
        },
        // 固定语义色阶（状态、危险操作）
        primary: {
          50: '#EFF6FF',
          100: '#DBEAFE',
          200: '#BFDBFE',
          300: '#93C5FD',
          400: '#60A5FA',
          500: '#3B82F6',
          600: '#2563EB',
          700: '#1D4ED8',
          800: '#1E40AF',
          900: '#1E3A8A',
        },
        success: {
          50: '#F0FDF4',
          100: '#DCFCE7',
          200: '#BBF7D0',
          300: '#86EFAC',
          400: '#4ADE80',
          500: '#22C55E',
          600: '#16A34A',
          700: '#15803D',
          800: '#166534',
          900: '#14532D',
        },
        warning: {
          50: '#FFFBEB',
          100: '#FEF3C7',
          200: '#FDE68A',
          300: '#FCD34D',
          400: '#FBBF24',
          500: '#F59E0B',
          600: '#D97706',
          700: '#B45309',
          800: '#92400E',
          900: '#78350F',
        },
        error: {
          50: '#FEF2F2',
          100: '#FEE2E2',
          200: '#FECACA',
          300: '#FCA5A5',
          400: '#F87171',
          500: '#EF4444',
          600: '#DC2626',
          700: '#B91C1C',
          800: '#991B1B',
          900: '#7F1D1D',
        },
      },
      borderRadius: {
        sm: '4px',
        md: '6px',
        lg: '8px',
        xl: '12px',
      },
      fontSize: {
        xs: ['12px', { lineHeight: '16px' }],
        sm: ['13px', { lineHeight: '20px' }],
        base: ['14px', { lineHeight: '22px' }],
        lg: ['16px', { lineHeight: '24px' }],
        xl: ['18px', { lineHeight: '26px' }],
      },
      boxShadow: {
        sm: '0 1px 2px 0 rgb(0 0 0 / 0.05)',
        md: '0 4px 12px 0 rgb(0 0 0 / 0.12), 0 2px 4px -2px rgb(0 0 0 / 0.08)',
        lg: '0 12px 32px -4px rgb(0 0 0 / 0.22), 0 4px 10px -4px rgb(0 0 0 / 0.12)',
      },
    },
  },
  plugins: [],
}
