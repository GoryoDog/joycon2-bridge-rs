# Joy-Con 2 Bridge v0.1.0-rc.3

Windows 11 x64 向けの実機検証前プレリリースです。**初めて使う場合は windows-x64-setup.exe** を選んでください。ポータブル ZIP も同じ内容です。更新時は先にエンジンを Stop し、アプリを閉じてください。

- VIIPER、署名済み usbip-win2 の必要ファイルと RTL8761BU 用ファームウェアを同梱。追加の Python、Zadig、ブラウザーは不要です。
- Controllers で専用 UB500 を左右別々に選び、Set up WinUSB → Use WinUSB で対象の 1 台を確認して変更します。管理者権限が必要です。選択した無線機に依存する通常の Bluetooth 接続は切れます。別の入力手段を確保してください。
- 対応は 2357:0604 の標準 bth.inf と winusb.inf の間に限定します。OEM パッケージへの自動変更や署名設定の変更は行いません。戻すときは Restore Bluetooth を使います。
- Find controller で各 Joy-Con 2 を選択し、Save setup、Set up output devices の順で仮想出力を準備します。必要なら再起動し、再確認後に Start を押します。
- 統合研究 03 の右 P0 に対する 96 bit 照合を `replay --input capture.jsonl --analyze-p0 --json` に追加しました。推定候補は通常入力に使いません。新しい記録には設定・履歴の境界を含み、旧形式も読み込めます。

- 統合研究 04 の換算値は再生に `--motion-output motion.jsonl --steam-scale` を追加して保存できます。GUI の接続先変更時はその側の補正値を解除します。

[日本語のセットアップと復元手順](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.3/docs/setup.md)

Application and installer are unsigned. Verify downloads against SHA256SUMS.
Hardware NOT_RUN includes actual WinUSB switching and rollback, non-admin HCI access, L/R radio streaming, virtual driver loading, G600 / G HUB coexistence, latency and Secure Boot / HVCI. A Windows refusal is an error. No broad filter or signing-policy fallback is used. Removing the app preserves hardware bindings and user data. Restore Bluetooth and remove owned virtual devices before uninstall if desired.
