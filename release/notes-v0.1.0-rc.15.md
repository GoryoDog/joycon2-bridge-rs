# Joy-Con 2 Bridge v0.1.0-rc.15

Windows 11 x64 プレリリース。左右の通常ボタンによる復帰と 0x05 の検証を 1 回の接続で行えます。

1. Both controllers を選び、エンジンとスキャンを止めます。消灯状態で **Diagnostics → Run short 05 test** を押します。
2. **press a button now** が表示された側の通常ボタンを 1 回押します。SYNC 長押しや再登録は不要です。
3. 結果は protocol-*.json に保存されます。広告の宛先判定、接続要求、リンク成立、ATT 準備、最初の通常入力と 0x05 を左右別に確認できます。

復帰だけを調べる場合は **Test button wake** を選びます。**Record 90 s motion test** でも復帰診断が自動で実行されます。90 秒試験のファイルにはボタンやモーションの生データが含まれます。

専用 UB500 2 台に一時 v26 を使います。復元未確認のときは試験終了後に該当 UB500 を抜き差ししてください。実機での復帰と通知の動作は未確認です。アプリとインストーラーは未署名です。更新前に Stop で停止して終了し、SHA256SUMS を確認してください。

[手順と判定](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.15/docs/trial.md)
