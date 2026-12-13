// Game Patch Tools：AS Patch Finder が拡張機能に入っていることを、ページの <html> に印（data-apf-ext="<版>"）で知らせる。
// Tampermonkey の AS Patch Finder 2.1.0 はこの印を見ると、自分では動かずに止まり、保存を拡張機能へ渡す役だけをする
// （パネルが 2 つ出たり、2 つが同じ作業をしたりしないように）。document_start で、ユーザースクリプトより先に付ける。
'use strict';
document.documentElement.setAttribute('data-apf-ext', chrome.runtime.getManifest().version);
