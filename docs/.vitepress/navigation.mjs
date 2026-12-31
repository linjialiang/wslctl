// Keep matching routes together so a language switch stays on the current topic.
const groups = [
  ['User guide', '使用指南', [
    ['guide/', 'Getting started', '快速开始'],
    ['guide/installation', 'Download & installation', '下载与安装'],
    ['guide/platform', 'WSL platform & restart', 'WSL 平台与重启'],
    ['guide/distributions', 'Install a distribution', '安装发行版'],
    ['guide/instances', 'Manage instances', '实例管理'],
    ['guide/software', 'Software & developer tools', '软件与开发工具'],
    ['guide/ssh', 'Accounts and SSH', '账号与 SSH 登录'],
    ['guide/backup', 'Backup, restore & removal', '备份、恢复与卸载'],
    ['guide/network', 'Network & mirrors', '网络与镜像'],
    ['guide/recovery', 'Repair & resume', '修复与续装']
  ]],
  ['Reference', '参考手册', [
    ['reference/cli', 'CLI reference', '命令行参考'],
    ['reference/diagnostics', 'Reports & exit codes', '报告与退出码']
  ]],
  ['Development', '开发指南', [
    ['development/', 'Build from source', '从源码构建'],
    ['development/architecture', 'Architecture', '架构设计'],
    ['development/standards', 'Coding standards', '编码规范'],
    ['development/security', 'Security requirements', '安全规范'],
    ['development/i18n', 'Internationalization', '国际化开发'],
    ['development/ai', 'AI development guidelines', 'AI 开发规范'],
    ['development/testing', 'Testing & acceptance', '测试与验收']
  ]],
  ['CI/CD', '自动构建与发布', [
    ['ci/', 'Pipeline overview', '流水线概览'],
    ['ci/build-environment', 'Build environment', '构建环境'],
    ['ci/github', 'GitHub Actions', 'GitHub Actions'],
    ['ci/gitee', 'Gitee Go', 'Gitee Go'],
    ['ci/cnb', 'CNB', 'CNB'],
    ['ci/release', 'Release workflow', '版本发布流程'],
    ['ci/troubleshooting', 'CI troubleshooting', '流水线故障排查']
  ]]
]

export function navigation(chinese) {
  const prefix = chinese ? '/zh/' : '/'
  const sidebar = groups.map(([en, zh, pages]) => ({
    text: chinese ? zh : en,
    items: pages.map(([path, english, chineseText]) => ({
      text: chinese ? chineseText : english,
      link: prefix + path
    }))
  }))
  const nav = sidebar.map(({ text, items }) => ({ text, link: items[0].link }))
  return { nav, sidebar }
}
