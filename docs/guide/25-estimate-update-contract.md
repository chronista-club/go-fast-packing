# 25. 保存adapterから更新契約を使う

> **Status**: Draft
> **Related**: spec 25、design 25

開発者向けの接続契約です。現時点のアプリに新しい保存操作は追加していません。

1. 呼出元で、案件ID・積算案ID、読み取ったrevisionと履歴先頭IDを固定します。
2. 意味のある操作ごとにUUID v7の操作IDを作り、種別・構造化入力・理由を`UpdateRequest`へ入れます。
   同じ操作の再送では要求全体を維持します。訂正や再読後の別操作には新しいIDを使います。
3. `CaseFile::transaction_locked`（`LockedCase::witness()`）で得た排他証跡トークン `ExclusiveLockWitness` の下で読み直したスナップショットから導出した`LockedCurrentVersion`と参照履歴を`plan_update`へ渡します（読取専用の鎖検査には`verify_history_chain`を使います）。
4. `Prepare`なら、design 25の保存条件に従って履歴と現在データを公開します。
   `AlreadyApplied`なら再適用せず、現在版を再表示します。古い採用版へ戻しません。

版競合では最新の状態を示して意図を確認します。自動的にexpectedを最新へ置き換えて再送しません。
履歴欠落や破損、未知版は空の履歴として扱いません。操作IDの内容違いは再送処理の誤りとして拒否します。

検証は`cargo test -p gfp-estimate-core --test update_contract`です。
この試験は純粋な判定を検証します。実ファイルの永続化とアプリでの保存・再起動は、保存adapter接続時の別検証です。
