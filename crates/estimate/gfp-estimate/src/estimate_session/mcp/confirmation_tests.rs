use super::*;

#[tokio::test]
async fn mcp_confirmation_survives_legacy_writer_and_reopen_without_duplicate_apply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("GFP/estimate/sessions.kdl");
    gfp_case_store::store::CaseFile::new(
        root.join("GFP/project.kdl"),
        gfp_case_store::codec::Kind::Project,
    )
    .scoped(root)
    .save(&json!({"id":"p"}))
    .unwrap();
    let store = Arc::new(
        EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap(),
    );
    let s = store
        .create("確認用", vec![], vec![], vec![])
        .await
        .unwrap();
    let events = super::super::new_event_bus();
    let mut changed = events.subscribe();
    let mcp = EstimateMcp::new(
        store.clone(),
        events,
        root.join("GFP/estimate/docs"),
        true,
        None,
        None,
    );
    let state = mcp
        .get_confirmations(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let request = json!({"target":state["target"],"expected":state["current"],"operation_id":uuid::Uuid::now_v7(),
        "intent":{"kind":"confirmation.add","reason":"資料の不一致を記録","data":{
            "id":uuid::Uuid::now_v7(),"question":"土間厚さは？","evidence":"S-09と説明書","item_ids":[]}}});
    let input = || {
        Parameters(
            serde_json::from_value::<RecordConfirmationInput>(json!({"request":request})).unwrap(),
        )
    };
    let saved = mcp.record_confirmation(input()).await;
    assert!(matches!(saved, ToolReply::Success(_)), "{saved}");
    assert_eq!(changed.try_recv().unwrap()["revision"], 2);
    let item=serde_json::from_value(json!({"id":"i","name":"土間","category":"躯体","quantity":2,"unit":"m3","unit_price":100,"source":"manual"})).unwrap();
    store.add_item(&s.id, item).await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let retry = mcp.record_confirmation(input()).await;
    assert!(matches!(retry, ToolReply::Success(_)), "{retry}");
    let receipt: serde_json::Value = serde_json::from_str(&retry).unwrap();
    assert_eq!(receipt["already_applied"], true);
    assert_eq!(receipt["applied"]["revision"], 2);
    assert_eq!(receipt["current"]["revision"], 3);
    assert!(changed.try_recv().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let reopened = EstimateSessionStore::open_scoped(path, None, Some(root.into()))
        .await
        .unwrap();
    let current = reopened.get(&s.id).await.unwrap();
    assert_eq!(current.revision, 3);
    assert_eq!(current.items[0].quantity, 2.0);
    assert_eq!(current.confirmations.len(), 1);
    let read = mcp
        .get_session(Parameters(SessionIdInput { session_id: s.id }))
        .await;
    let read: serde_json::Value = serde_json::from_str(&read).unwrap();
    assert_eq!(
        read["session"]["confirmations"][0]["question"],
        "土間厚さは？"
    );
    assert_eq!(read["session"]["total"], 200);
}
#[tokio::test]
async fn mcp_premise_survives_legacy_writer_and_reopen_without_duplicate_apply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("GFP/estimate/sessions.kdl");
    gfp_case_store::store::CaseFile::new(
        root.join("GFP/project.kdl"),
        gfp_case_store::codec::Kind::Project,
    )
    .scoped(root)
    .save(&json!({"id":"p"}))
    .unwrap();
    let store = Arc::new(
        EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap(),
    );
    let s = store
        .create("確認用", vec![], vec![], vec![])
        .await
        .unwrap();
    let events = super::super::new_event_bus();
    let mut changed = events.subscribe();
    let mcp = EstimateMcp::new(
        store.clone(),
        events,
        root.join("GFP/estimate/docs"),
        true,
        None,
        None,
    );
    let state = mcp
        .get_premises(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let request = json!({"target":state["target"],"expected":state["current"],"operation_id":uuid::Uuid::now_v7(),
        "intent":{"kind":"premise.save","reason":"資料の不一致を記録","data":{
            "id":uuid::Uuid::now_v7(),"draft":{"title":"土間厚さ","statement":"120mmと仮定","application":"1階","scope":{"kind":"session"},"status":"provisional","evidence":"設計照会","confirmation_ids":[],"sources":[]}}}});
    let input = || {
        Parameters(
            serde_json::from_value::<RecordPremiseInput>(json!({"request":request})).unwrap(),
        )
    };
    let saved = mcp.record_premise(input()).await;
    assert!(matches!(saved, ToolReply::Success(_)), "{saved}");
    assert_eq!(changed.try_recv().unwrap()["revision"], 2);
    let item=serde_json::from_value(json!({"id":"i","name":"土間","category":"躯体","quantity":2,"unit":"m3","unit_price":100,"source":"manual"})).unwrap();
    store.add_item(&s.id, item).await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let retry = mcp.record_premise(input()).await;
    assert!(matches!(retry, ToolReply::Success(_)), "{retry}");
    let receipt: serde_json::Value = serde_json::from_str(&retry).unwrap();
    assert_eq!(receipt["already_applied"], true);
    assert_eq!(receipt["applied"]["revision"], 2);
    assert_eq!(receipt["current"]["revision"], 3);
    assert!(changed.try_recv().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let reopened = EstimateSessionStore::open_scoped(path, None, Some(root.into()))
        .await
        .unwrap();
    let current = reopened.get(&s.id).await.unwrap();
    assert_eq!(current.revision, 3);
    assert_eq!(current.items[0].quantity, 2.0);
    assert_eq!(current.premises.len(), 1);
    let read = mcp
        .get_session(Parameters(SessionIdInput { session_id: s.id }))
        .await;
    let read: serde_json::Value = serde_json::from_str(&read).unwrap();
    assert_eq!(read["session"]["premises"][0]["draft"]["title"], "土間厚さ");
    assert_eq!(read["session"]["total"], 200);
}
#[tokio::test]
async fn mcp_strategy_survives_legacy_writer_and_reopen_without_duplicate_apply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("GFP/estimate/sessions.kdl");
    gfp_case_store::store::CaseFile::new(
        root.join("GFP/project.kdl"),
        gfp_case_store::codec::Kind::Project,
    )
    .scoped(root)
    .save(&json!({"id":"p"}))
    .unwrap();
    let store = Arc::new(
        EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap(),
    );
    let s = store
        .create("確認用", vec![], vec![], vec![])
        .await
        .unwrap();
    let events = super::super::new_event_bus();
    let mut changed = events.subscribe();
    let mcp = EstimateMcp::new(
        store.clone(),
        events,
        root.join("GFP/estimate/docs"),
        true,
        None,
        None,
    );
    let state = mcp
        .get_strategy(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    assert!(matches!(state, ToolReply::Success(_)), "{state}");
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let request = json!({"target":state["target"],"expected":state["current"],"operation_id":uuid::Uuid::now_v7(),
        "intent":{"kind":"strategy.save","reason":"方針を保存","data":{"content":{"summary":"土間を先行","work_order":["図面確認"],"hold_policy":"未回答は保留"}}}});
    let input = || {
        Parameters(
            serde_json::from_value::<RecordStrategyInput>(json!({"request":request})).unwrap(),
        )
    };
    let saved = mcp.record_strategy(input()).await;
    assert!(matches!(saved, ToolReply::Success(_)), "{saved}");
    assert_eq!(changed.try_recv().unwrap()["revision"], 2);
    let item=serde_json::from_value(json!({"id":"i","name":"土間","category":"躯体","quantity":2,"unit":"m3","unit_price":100,"source":"manual"})).unwrap();
    store.add_item(&s.id, item).await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let retry = mcp.record_strategy(input()).await;
    assert!(matches!(retry, ToolReply::Success(_)), "{retry}");
    let receipt: serde_json::Value = serde_json::from_str(&retry).unwrap();
    assert_eq!(receipt["already_applied"], true);
    assert_eq!(receipt["applied"]["revision"], 2);
    assert_eq!(receipt["current"]["revision"], 3);
    assert!(changed.try_recv().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let reopened = EstimateSessionStore::open_scoped(path, None, Some(root.into()))
        .await
        .unwrap();
    let current = reopened.get(&s.id).await.unwrap();
    assert_eq!(current.revision, 3);
    assert_eq!(current.items[0].quantity, 2.0);
    assert!(current.strategy.is_some());
    let read = mcp
        .get_session(Parameters(SessionIdInput { session_id: s.id }))
        .await;
    let read: serde_json::Value = serde_json::from_str(&read).unwrap();
    assert_eq!(
        read["session"]["strategy"]["draft"]["content"]["summary"],
        "土間を先行"
    );
    assert_eq!(
        read["session"]["strategy_review"]["draft"]["items_changed"],
        true
    );
    assert_eq!(read["session"]["total"], 200);
}
#[tokio::test]
async fn mcp_quantity_calculation_rejects_adoption_and_preserves_results_after_other_updates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("GFP/estimate/sessions.kdl");
    gfp_case_store::store::CaseFile::new(
        root.join("GFP/project.kdl"),
        gfp_case_store::codec::Kind::Project,
    )
    .scoped(root)
    .save(&json!({"id":"p"}))
    .unwrap();
    let store = Arc::new(
        EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
            .await
            .unwrap(),
    );
    let item=serde_json::from_value(json!({"id":"slab","name":"床","category":"躯体","quantity":2,"unit":"m3","unit_price":100,"source":"manual"})).unwrap();
    let s = store
        .create("架空試算", vec![], vec![item], vec![])
        .await
        .unwrap();
    for (kind, data) in [
        (
            "strategy.save",
            json!({"content":{"summary":"試算","work_order":["入力"],"hold_policy":"保留"}}),
        ),
        ("strategy.confirm", json!({})),
    ] {
        let state = store.read_strategy(&s.id).await.unwrap();
        store.record_strategy(serde_json::from_value(json!({"target":state.target,"expected":state.current,"operation_id":uuid::Uuid::now_v7(),"intent":{"kind":kind,"reason":"架空基準","data":data}})).unwrap()).await.unwrap();
    }
    let events = super::super::new_event_bus();
    let mut changed = events.subscribe();
    let mcp = EstimateMcp::new(
        store.clone(),
        events,
        root.join("GFP/estimate/docs"),
        true,
        None,
        None,
    );
    let state = mcp
        .get_quantity_calculations(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    assert!(matches!(state, ToolReply::Success(_)), "{state}");
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let evidence = json!({"note":"架空入力","sources":[],"confidence":"assumed"});
    let id = uuid::Uuid::now_v7();
    let request = json!({"target":state["target"],"expected":state["current"],"operation_id":uuid::Uuid::now_v7(),"intent":{"kind":"quantity_calculation.save","reason":"試算入力","data":{"id":id,"item_id":"slab","input":{"kind":"included","model":{"width":{"mm":10000,"evidence":evidence},"length":{"mm":8000,"evidence":evidence},"thickness":{"mm":120,"evidence":evidence},"deductions":[]}}}}});
    let input = |request: serde_json::Value| {
        Parameters(
            serde_json::from_value::<RecordQuantityCalculationInput>(json!({"request":request}))
                .unwrap(),
        )
    };
    let saved = mcp
        .record_quantity_calculation(input(request.clone()))
        .await;
    assert!(matches!(saved, ToolReply::Success(_)), "{saved}");
    let receipt: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(changed.try_recv().unwrap()["revision"], 4);
    let calculate = json!({"target":state["target"],"expected":receipt["current"],"operation_id":uuid::Uuid::now_v7(),"intent":{"kind":"quantity_calculation.calculate","reason":"保存入力の試算","data":{"id":id,"draft_revision":1}}});
    let result = mcp
        .record_quantity_calculation(input(calculate.clone()))
        .await;
    assert!(matches!(result, ToolReply::Success(_)), "{result}");
    assert_eq!(changed.try_recv().unwrap()["revision"], 5);
    let item=serde_json::from_value(json!({"id":"other","name":"別明細","category":"躯体","quantity":1,"unit":"式","unit_price":50,"source":"manual"})).unwrap();
    store.add_item(&s.id, item).await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let retry = mcp
        .record_quantity_calculation(input(calculate.clone()))
        .await;
    let receipt: serde_json::Value = serde_json::from_str(&retry).unwrap();
    assert_eq!(receipt["already_applied"], true);
    assert_eq!(receipt["current"]["revision"], 6);
    assert!(changed.try_recv().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let reopened = EstimateSessionStore::open_scoped(path.clone(), None, Some(root.into()))
        .await
        .unwrap();
    let current = reopened.get(&s.id).await.unwrap();
    assert_eq!(
        current.quantity_calculations[0]
            .result
            .as_ref()
            .unwrap()
            .output
            .raw_m3,
        "9.6"
    );
    assert_eq!(current.items[0].quantity, 2.0);
    let read = mcp
        .get_session(Parameters(SessionIdInput {
            session_id: s.id.clone(),
        }))
        .await;
    let read: serde_json::Value = serde_json::from_str(&read).unwrap();
    assert_eq!(
        read["session"]["quantity_calculation_reviews"][0]["upstream_changed"],
        true
    );
    assert_eq!(read["session"]["total"], 250);
    let mut adopt = calculate;
    adopt["operation_id"] = json!(uuid::Uuid::now_v7());
    adopt["expected"] = receipt["current"].clone();
    adopt["intent"]["kind"] = json!("quantity_calculation.adopt");
    assert!(matches!(
        mcp.record_quantity_calculation(input(adopt)).await,
        ToolReply::Failure(_)
    ));
    assert_eq!(std::fs::read(path).unwrap(), before);
}
