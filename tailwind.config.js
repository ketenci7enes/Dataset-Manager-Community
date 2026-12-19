module.exports = {
  darkMode: 'class',
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}"
  ],
  theme: {
    extend: {
      colors: {
        bg: 'rgb(var(--rgb-bg) / <alpha-value>)',
        'bg-subtle': 'var(--bg-subtle)',
        surface: 'rgb(var(--rgb-surface) / <alpha-value>)',
        'surface-2': 'var(--surface-hover)',
        'surface-hover': 'var(--surface-hover)',
        'surface-active': 'var(--surface-active)',
        border: 'var(--border)',
        'border-strong': 'var(--border-strong)',
        ink: 'var(--text)',
        muted: 'var(--text-secondary)',
        subtle: 'var(--text-muted)',
        accent: {
          DEFAULT: 'rgb(var(--rgb-accent) / <alpha-value>)',
          hover: 'var(--accent-hover)',
          fg: 'var(--accent-fg)',
          soft: 'var(--accent-soft)',
          'soft-border': 'var(--accent-soft-border)',
          'text-soft': 'var(--accent-text-soft)',
        },
        warning: {
          DEFAULT: 'rgb(var(--rgb-warning) / <alpha-value>)',
          bg: 'var(--warning-bg)',
          border: 'var(--warning-border)',
        },
        success: {
          DEFAULT: 'rgb(var(--rgb-success) / <alpha-value>)',
          soft: 'var(--success-soft)',
          'text-soft': 'var(--success-text-soft)',
        },
        danger: {
          DEFAULT: 'rgb(var(--rgb-danger) / <alpha-value>)',
          soft: 'var(--danger-soft)',
          'text-soft': 'var(--danger-text-soft)',
        },
      },
      fontFamily: {
        sans: ['var(--font-ui)'],
        mono: ['var(--font-mono)'],
      },
      borderRadius: {
        sm: '3px', DEFAULT: '4px', md: '4px', lg: '4px', xl: '6px', '2xl': '6px', '3xl': '6px',
      },
      keyframes: {
        'fade-in': {
          from: { opacity: '0' },
          to: { opacity: '1' },
        },
      },
      animation: {
        'fade-in': 'fade-in 150ms ease-out',
      },
    },
  },
  plugins: [],
};
