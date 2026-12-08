//! A picture put up as the desktop's wallpaper is kept for the account and given back as it came.

mod common;

use common::spawn_app_with;

/// The smallest PNG there is: one see-through pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
    0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[tokio::test]
async fn a_wallpaper_is_kept_for_whoever_is_signed_in_and_given_back_as_it_came() {
    let app = spawn_app_with(|_| {}).await;
    assert_eq!(app.client.get(app.url("/api/wallpaper")).send().await.unwrap().status(), 401);
    let client = app.login().await;
    assert_eq!(client.get(app.url("/api/wallpaper")).send().await.unwrap().status(), 404);

    let put = client.put(app.url("/api/wallpaper")).header("content-type", "image/png").body(PIXEL.to_vec()).send().await.unwrap();
    assert_eq!(put.status(), 204);
    // Another device of the same account gets the same picture.
    let other = app.login_again().await;
    let got = other.get(app.url("/api/wallpaper")).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], "image/png");
    assert_eq!(got.bytes().await.unwrap().as_ref(), PIXEL);

    assert_eq!(client.delete(app.url("/api/wallpaper")).send().await.unwrap().status(), 204);
    assert_eq!(client.get(app.url("/api/wallpaper")).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn only_a_picture_of_a_sensible_size_is_taken() {
    let app = spawn_app_with(|_| {}).await;
    let client = app.login().await;
    let text = client.put(app.url("/api/wallpaper")).header("content-type", "text/html").body("<script></script>").send().await.unwrap();
    assert_eq!(text.status(), 400);
    let empty = client.put(app.url("/api/wallpaper")).header("content-type", "image/png").body(Vec::<u8>::new()).send().await.unwrap();
    assert_eq!(empty.status(), 400);
    let huge = client.put(app.url("/api/wallpaper")).header("content-type", "image/jpeg").body(vec![0u8; 21 * 1024 * 1024]).send().await.unwrap();
    assert_eq!(huge.status(), 413);
    assert_eq!(client.get(app.url("/api/wallpaper")).send().await.unwrap().status(), 404);
}
