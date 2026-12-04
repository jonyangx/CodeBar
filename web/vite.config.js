import { defineConfig } from 'vitest/config';
import { viteSingleFile } from 'vite-plugin-singlefile';

// Both Rust hosts embed the HTML, including its JavaScript and CSS.
export default defineConfig(({ mode }) => {
  const android = mode === 'android';
  return {
    build: {
      outDir: android ? '../andriod/.generated/web' : '../static/dist',
      emptyOutDir: true,
      cssCodeSplit: false,
      reportCompressedSize: false,
      // 手机系统 WebView 可能多年未更新（如 Android 7.1 自带 Chrome/83），
      // 默认 modules 基线（chrome87+）会残留 ES2021+ 语法导致整包解析失败。
      ...(android ? { target: 'es2019' } : {}),
    },
    plugins: [
      android && {
        name: 'codebar-android-viewport',
        transformIndexHtml: {
          order: 'pre',
          handler: (html) => html.replace('initial-scale=1.0', 'initial-scale=1.0, interactive-widget=resizes-content'),
        },
      },
      viteSingleFile(),
    ],
    test: {
      environment: 'node',
      include: ['src/**/*.test.js'],
    },
  };
});
