/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{js,jsx}'],
  theme: {
    extend: {
      colors: {
        espresso: { DEFAULT: '#1D1D1F', 800: '#2C2C2E', 700: '#3A3A3C', 600: '#636366' },
        bench: '#F5F5F7',
        line: '#E5E5EA',
        roast: { DEFAULT: '#0071E3', dark: '#0062C4', light: '#E8F1FC' },
        bean: { DEFAULT: '#248A3D', light: '#E6F4EA' },
        signal: { DEFAULT: '#0071E3', light: '#E8F1FC' },
        warn: { DEFAULT: '#B7791F', light: '#F6EAD3' },
        danger: { DEFAULT: '#B23A2E', light: '#F5DEDB' },
        ink: { DEFAULT: '#1D1D1F', soft: '#6E6E73', faint: '#86868B' },
      },
      fontFamily: {
        sans: ['-apple-system', 'BlinkMacSystemFont', '"Inter"', 'system-ui', 'Segoe UI', 'Roboto', 'sans-serif'],
        display: ['"IBM Plex Sans Condensed"', '-apple-system', 'BlinkMacSystemFont', '"Inter"', 'system-ui', 'sans-serif'],
      },
      borderRadius: { panel: '18px' },
    },
  },
  plugins: [],
}
