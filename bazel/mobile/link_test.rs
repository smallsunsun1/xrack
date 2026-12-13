use app_links::{Route, parse};

#[test]
fn exact_and_parameterized_links_round_trip_without_losing_data() {
    assert_eq!(
        Route::Landing.url(&[]).as_deref(),
        Some("https://shop.example.org/")
    );
    for root in ["https://shop.example.org", "https://shop.example.org/"] {
        assert_eq!(parse(root).unwrap().route, Route::Landing);
    }
    assert_eq!(
        Route::Login.url(&[]).as_deref(),
        Some("dev.example.auth://return/sign-in")
    );
    assert_eq!(
        parse("dev.example.shop://inbox").unwrap().route,
        Route::Home
    );
    let order = parse("dev.example.shop://orders/view/A+B?name=one+two").unwrap();
    assert_eq!(order.route, Route::Order { id: "A+B".into() });
    assert_eq!(order.query["name"], "one two");
    let web = Route::Web {
        store: "上海".into(),
        id: "A+B 25%".into(),
    };
    let url = web.url(&[("filter", "1&2+3=4/#")]).unwrap();
    assert_eq!(
        url,
        "https://shop.example.org/stores/%E4%B8%8A%E6%B5%B7/items/A%2BB%2025%25?filter=1%262%2B3%3D4%2F%23"
    );
    let parsed = parse(&url).unwrap();
    assert_eq!(parsed.route, web);
    assert_eq!(parsed.query["filter"], "1&2+3=4/#");
    assert!(web.url(&[("tag", "a"), ("tag", "b")]).is_none());
    assert!(web.url(&[("", "a")]).is_none());
}

#[test]
fn reject_unknown_origins_and_ambiguous_inputs_even_when_invoked_directly() {
    for url in [
        "dev.example.auth://orders/view/42",
        "dev.example.shop://return/sign-in",
        "dev.example.auth://return/sign-in/extra",
        "dev.example.auth://return/other",
        "https://shop.example.org@other.org/cart",
        "https://user@shop.example.org/cart",
        "https://shop.example.org:443/cart",
        "https://shop.example.org.other.org/cart",
        "https://shop.example.org/other/../cart",
        "http://shop.example.org/cart",
        "https://shop.example.org/stores/x/other/42",
        "dev.example.shop://orders/view/",
        "dev.example.shop://orders/view/%2e%2E",
        "dev.example.shop://orders/view/%00",
        "dev.example.shop://orders/view/a%2Fb",
        "dev.example.shop://orders/view/a%5Cb",
        "dev.example.shop://orders/view/%FF",
        "dev.example.shop://orders/view/%6",
        "dev.example.shop://orders/view/1#fragment",
        "dev.example.shop://orders/view/1?q=1&%71=2",
    ] {
        assert!(parse(url).is_none(), "{url}");
    }
}
