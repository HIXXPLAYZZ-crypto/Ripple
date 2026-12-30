export default [
  { ignores: [".next/**", "node_modules/**", "out/**", "*.ts", "*.tsx"] },
  {
    files: ["**/*.{js,mjs}"],
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: "module",
    },
    rules: {},
  },
];
