use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Hsla, IntoElement, Pixels, Result, SharedString, Styled, assets::Assets, svg,
};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Download,
        ExternalLink,
        House,
        Image,
        Inbox,
        Link,
        ChartColumn,
        Columns2,
        CircleQuestionMark,
        ListOrdered,
        ListChecks,
        Clipboard,
        PanelsTopLeft,
        ArrowUpRight
    ]
);

/// 正式单色品牌标志 SVG，绘制时由 `text_color` 适配当前主题。
const BRAND_MARK: &[u8] = include_bytes!("../../../assets/brand/svg/tenon-mark-mono-light.svg");
pub const BRAND_MARK_PATH: &str = "brand/tenon-mark.svg";

/// 返回按主题色渲染的 Tenon 品牌标志。
pub fn brand_mark(size: Pixels, color: Hsla) -> impl IntoElement + use<> {
    svg()
        .path(BRAND_MARK_PATH)
        .size(size)
        .text_color(color)
        .flex_none()
}

/// GPUI Kit 默认只内置组件用到的图标，其余的在这里补充。
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == BRAND_MARK_PATH {
            return Ok(Some(Cow::Borrowed(BRAND_MARK)));
        }
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        if path.is_empty() || path == "brand" {
            paths.push(BRAND_MARK_PATH.into());
        }
        Ok(paths)
    }
}
