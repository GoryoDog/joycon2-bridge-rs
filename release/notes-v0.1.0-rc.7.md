# Joy-Con 2 Bridge v0.1.0-rc.7

Windows 11 x64 向けのプレリリースです。更新する場合は **Stop** でエンジンを停止し、アプリを閉じてから **-setup.exe** で上書きしてください。Code 14 が出ている場合は先に Windows を再起動してください。

## セットアップの修正

- **VIIPER** の自動設定と **Set up output devices** が共通で使う処理を修正しました。新規の仮想コントローラーに所有権の保存先がない場合に作成します。RC6 でのエラー `-536870396`（`0xE0000204`）への対処です。同梱 INF の DriverVer（12.1.30.403）と usbip-win2 配布版（0.9.8.1）も区別します。
- **Set up WinUSB** から、専用の UB500 に割り当てられた OEM 版 BTHUSB も確認できるようにしました。起動に失敗している Code 31 の個体も対象です。対象機種に一致する署名済みの復元先が一意に特定できた場合のみ切り替えます。Windows が再起動を要求している個体は再起動後に **Refresh adapters** で確認します。
- **Bluetooth controller** は左右とも検索前からプルダウンで開けます。**Ready to scan** になったら Joy-Con 2 を接続待機にし、**Find controller** で検索して候補を選びます。アドレスの手入力は **Connection details** に移動しました。

通常の Bluetooth 接続が切れるため、別の入力手段を確保してください。元のドライバーは削除せず、復元は RC7 以降の **Restore Bluetooth** を使います。仮想出力の設定は UB500 の選択前に行えます。

[セットアップ手順](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.7/docs/setup.md) · [設定画面の例（モック）](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.7/docs/design/ub500/oem-normal.png) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.6...v0.1.0-rc.7)

## 検証範囲

アプリとインストーラーは未署名です。配布元と SHA256SUMS を確認してください。CI ではドライバーを変更せずにインストールと削除を検査します。実機での仮想デバイス作成、OEM ドライバーの切り替えと復元、Joy-Con 2 の通信、Steam Input、G600 との共存は未検証です。
