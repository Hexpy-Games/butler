const path = require("path");
const { getDefaultConfig } = require("expo/metro-config");
const config = getDefaultConfig(__dirname);
config.watchFolders = [...(config.watchFolders ?? []), path.resolve(__dirname, "../butler-protocol"), path.resolve(__dirname, "../butler-i18n"),
  path.resolve(__dirname, "../butler-app/client/ui/src/libs/design-system/components/ProviderLogo"),
  path.resolve(__dirname, "../butler-app/client/ui/src/libs/design-system/blocks/UsageBars"),
  path.resolve(__dirname, "../butler-app/client/ui/src/components/usage"),
  path.resolve(__dirname, "../butler-app/client/ui/src/libs/design-system/components/ButlerThinkingMark"),
  path.resolve(__dirname, "../butler-progress-projection"),
  path.resolve(__dirname, "../butler-agent/rust/crates/butler-runtime/src/capabilities/catalog"),
];
config.transformer.babelTransformerPath = require.resolve("./metro.pdfjs-transformer.js");
module.exports = config;
