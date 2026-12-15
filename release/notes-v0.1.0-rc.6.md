# Joy-Con 2 Bridge v0.1.0-rc.6

Windows 11 x64 向けのプレリリースです。更新前にエンジンを **Stop** してアプリを閉じ、通常は末尾が **-setup.exe** のファイルで上書きインストールしてください。

## 複数の UB500 を接続したとき

**Controllers → Connection setup · WinUSB → Refresh adapters** から対象を選びます。設定が開いている場合は **Hide setup** と表示されます。

- 接続中の UB500（2357:0604）を Windows のデバイス一覧からも取得します。通信が開始できていない個体も選べるようにし、警告コードとポートを表示します。
- **Set up WinUSB** は未選択時も表示され、操作できない場合は理由を確認できます。標準 Bluetooth と確認できた個体を選び、ポートと ID を照合して **Use WinUSB** を押してください。元に戻す操作は **Restore Bluetooth** です。
- 切り替えた個体を使う通常の Bluetooth 接続は切断されます。別の入力手段を確保してください。インストーラーは物理アダプターを変更しません。

## VIIPER の仮想出力

インストーラーは VIIPER と署名済み USB/IP ドライバーを配置し、Bridge 専用の仮想コントローラーとハブを自動設定します。UB500 を選択する必要はありません。ZIP 版、再試行時、または `/SKIPOUTPUT=1` で自動設定を省いた場合は **Set up output devices** を使用します。終了コード 11 は出力設定の未完了、13 は Windows の再起動待ちです。

[セットアップ手順](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.6/docs/setup.md) · [警告表示の例（モック）](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.6/docs/design/ub500/warning-compact.png) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.5...v0.1.0-rc.6)

## 検証範囲

アプリとインストーラーは未署名です。配布元と SHA256SUMS を確認してください。CI ではドライバー変更を省いてインストールと削除を検査します。実際の警告状態での切り替え、仮想デバイス作成、Steam Input および G600 との共存は実機未検証です。
