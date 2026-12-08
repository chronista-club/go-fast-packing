pub fn classify_discipline(name: Option<&str>, drawing_no: Option<&str>) -> Option<String> {
    let hay = name.unwrap_or("");

    if hay.contains("電気") {
        return Some("電気".into());
    }
    if hay.contains("機械")
        || hay.contains("空調")
        || hay.contains("換気")
        || hay.contains("衛生")
        || hay.contains("給排水")
        || hay.contains("給水")
        || hay.contains("排水")
    {
        return Some("機械設備".into());
    }
    if hay.contains("構造")
        || hay.contains("基礎伏")
        || hay.contains("梁伏")
        || hay.contains("床伏")
        || hay.contains("杭伏")
        || hay.contains("軸組")
    {
        return Some("構造".into());
    }
    if hay.contains("外構") || hay.contains("造成") || hay.contains("開発") {
        return Some("外構".into());
    }
    if hay.contains("意匠") {
        return Some("意匠".into());
    }

    if let Some(no) = drawing_no
        && let Some(c) = no.trim().chars().find(|c| c.is_ascii_alphabetic())
    {
        match c.to_ascii_uppercase() {
            'A' => return Some("意匠".into()),
            'S' => return Some("構造".into()),
            'E' => return Some("電気".into()),
            'M' | 'P' => return Some("機械設備".into()),
            _ => {}
        }
    }

    if hay.contains("平面図")
        || hay.contains("立面図")
        || hay.contains("断面図")
        || hay.contains("展開図")
        || hay.contains("矩計")
        || hay.contains("配置図")
    {
        return Some("意匠".into());
    }
    None
}
