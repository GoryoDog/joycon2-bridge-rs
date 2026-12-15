# Joy-Con 2 Bridge v0.1.0-rc.16

Windows 11 x64 プレリリース。更新前は Stop で停止してアプリを終了し、SHA256SUMS を確認してください。アプリとインストーラーは未署名です。

1. 再登録せず Both controllers でスキャンとエンジンを停止し、左右が消灯した状態で **Diagnostics → Test 400 Hz + 05** を実行します。
2. **press a button now** が出た側で通常ボタンを一度押します。**hold SYNC now** が出た側だけ SYNC を長押しします。
3. 結果の protocol400-*.json で通常ボタンと SYNC の広告、接続、保存先の一致、入力レートと 0x05 の比較を確認します。

専用 UB500 2 台の RAM に一時的に v28 を使用します。selector_restored が false なら終了後に対象を抜き差ししてください。200 Hz 試験は v26 のままです。400 Hz 試験に仮想出力はありません。実機での復帰・400 Hz・並列受信は未確認です。

診断では登録を書き換えません。任意の Register に応答検証と保存先の読み戻しを追加しました。実行すると Switch 2 の登録が置き換わる場合があります。
