import { defineConfig } from "vitepress";

// GitHub Pages serves project sites under /<repository>/. The workflow sets both.
const repository = process.env.GITHUB_REPOSITORY;
const github = repository && `https://github.com/${repository}`;

export default defineConfig({
  title: "Trellis",
  description: "An open-source Git client for Windows",
  base: process.env.SITE_BASE ?? "/",
  head: [["link", { rel: "icon", href: `${process.env.SITE_BASE ?? "/"}icon.svg` }]],
  // The shortcuts page reads the command list from the app.
  vite: { server: { fs: { allow: [".."] } } },
  themeConfig: {
    logo: "/icon.svg",
    nav: [
      { text: "Guide", link: "/guide/getting-started" },
      ...(github ? [{ text: "Download", link: `${github}/releases/latest` }] : []),
    ],
    sidebar: [
      { text: "Getting started", link: "/guide/getting-started" },
      { text: "Graph and search", link: "/guide/graph" },
      { text: "Changes and commits", link: "/guide/changes" },
      { text: "Branches and remotes", link: "/guide/branches" },
      { text: "Rebase and conflicts", link: "/guide/rebase" },
      { text: "Undo", link: "/guide/undo" },
      { text: "Pull requests and CI", link: "/guide/hosting" },
      { text: "Submodules, worktrees, LFS", link: "/guide/advanced" },
      { text: "Profiles and settings", link: "/guide/settings" },
      { text: "Keyboard shortcuts", link: "/guide/shortcuts" },
    ],
    search: { provider: "local" },
    socialLinks: github ? [{ icon: "github", link: github }] : [],
    footer: { message: "Released under GPL-3.0-or-later." },
  },
});
