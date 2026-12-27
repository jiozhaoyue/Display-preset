import { defineConfig } from 'vitepress';

export default defineConfig({
  base: '/Display-preset/',
  cleanUrls: true,
  ignoreDeadLinks: true,
  srcExclude: [],
  rewrites: {
    'index.en.md': 'en/index.md',
  },
  locales: {
    root: {
      label: '简体中文',
      lang: 'zh-CN',
      title: 'Display-preset',
      description: '跨平台触控屏绑定、屏幕旋转与显示预设管理',
      themeConfig: {
        nav: [
          { text: '首页', link: '/' },
          { text: '构建', link: '/build' }, { text: 'CLI', link: '/cli' },
          { text: 'GitHub', link: 'https://github.com/jiozhaoyue/Display-preset' },
        ],
      },
    },
    en: {
      label: 'English',
      lang: 'en-US',
      title: 'Display-preset',
      description: 'Cross-Platform Touchscreen Binding & Display Preset Manager',
      themeConfig: {
        nav: [
          { text: 'Home', link: '/en/' },
          { text: 'GitHub', link: 'https://github.com/jiozhaoyue/Display-preset' },
        ],
      },
    },
  },
  themeConfig: {
    search: { provider: 'local' },
    socialLinks: [{ icon: 'github', link: 'https://github.com/jiozhaoyue/Display-preset' }],
  },
});
