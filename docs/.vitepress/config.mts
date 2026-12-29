import { defineConfig } from 'vitepress'
import { navigation } from './navigation.mjs'

export default defineConfig({
  title: 'wslctl',
  description: 'Install and manage WSL distributions on Windows x64.',
  locales: {
    root: {
      label: 'English',
      lang: 'en',
      themeConfig: navigation(false)
    },
    zh: {
      label: '简体中文',
      lang: 'zh-CN',
      title: 'wsl 管家',
      description: '在 Windows x64 上安装和管理 WSL 发行版。',
      themeConfig: {
        ...navigation(true),
        outline: { label: '本页目录' },
        docFooter: { prev: '上一页', next: '下一页' },
        darkModeSwitchLabel: '外观',
        lightModeSwitchTitle: '切换到浅色模式',
        darkModeSwitchTitle: '切换到深色模式',
        sidebarMenuLabel: '菜单',
        returnToTopLabel: '返回顶部',
        langMenuLabel: '切换语言',
        skipToContentLabel: '跳到正文'
      }
    }
  },
  themeConfig: {
    i18nRouting: true,
    search: {
      provider: 'local',
      options: {
        locales: {
          zh: {
            translations: {
              button: { buttonText: '搜索', buttonAriaLabel: '搜索文档' },
              modal: {
                displayDetails: '显示详情',
                resetButtonTitle: '清空搜索',
                backButtonTitle: '关闭搜索',
                noResultsText: '找不到相关内容',
                footer: {
                  selectText: '选择', selectKeyAriaLabel: '回车',
                  navigateText: '切换', navigateUpKeyAriaLabel: '上一项',
                  navigateDownKeyAriaLabel: '下一项', closeText: '关闭',
                  closeKeyAriaLabel: '退出'
                }
              }
            }
          }
        }
      }
    }
  }
})
