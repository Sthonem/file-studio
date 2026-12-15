/** @type {import('tailwindcss').Config} */
module.exports = {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{js,ts,jsx,tsx}'],
  theme: {
    extend: {
      colors: {
        brand: {
          DEFAULT: '#0D9488',
          hover: '#0F766E',
          soft: 'rgba(13, 148, 136, 0.12)',
        },
        accent: {
          DEFAULT: '#E5322D',
          soft: 'rgba(229, 50, 45, 0.12)',
        },
      },
    },
  },
  plugins: [],
};
