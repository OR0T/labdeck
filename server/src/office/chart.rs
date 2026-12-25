//! A chart part's cached values, enough to draw it simply. What this cannot draw is said.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::color::{self, Theme};
use super::xml::Node;

const SERIES_MAX: usize = 24;
const POINTS_MAX: usize = 1000;

fn cache(node: Option<&Node>) -> Vec<(usize, String)> {
    let Some(node) = node else { return Vec::new() };
    let holder = ["strCache", "numCache", "strLit", "numLit", "lvl"].iter().find_map(|name| node.find(name));
    let Some(holder) = holder else {
        return node.child("v").map(|v| vec![(0, v.all_text())]).unwrap_or_default();
    };
    holder
        .children("pt")
        .take(POINTS_MAX)
        .filter_map(|pt| {
            let at = pt.num("idx").unwrap_or(0.0) as usize;
            (at < POINTS_MAX).then(|| (at, pt.child("v").map(Node::all_text).unwrap_or_default().chars().take(120).collect()))
        })
        .collect()
}

fn spread<T: Clone + Default>(points: Vec<(usize, T)>) -> Vec<T> {
    let len = points.iter().map(|(i, _)| i + 1).max().unwrap_or(0);
    let mut out = vec![T::default(); len];
    for (at, value) in points {
        if let Some(slot) = out.get_mut(at) {
            *slot = value;
        }
    }
    out
}

fn numbers(node: Option<&Node>) -> Vec<Option<f64>> {
    spread(cache(node).into_iter().map(|(i, v)| (i, v.trim().parse::<f64>().ok().filter(|v| v.is_finite()))).collect())
}

/// The drawing of a chart, none for a kind that is not drawn or a chart with no stored values.
pub fn read(root: &Node, theme: &Theme, map: &HashMap<String, String>) -> Option<Value> {
    let chart = root.child("chart")?;
    let area = chart.child("plotArea")?;
    let plot = area.elements().find(|n| n.name.ends_with("Chart"))?;
    let kind = match plot.name.as_str() {
        "barChart" | "bar3DChart" => "bar",
        "lineChart" | "line3DChart" => "line",
        "areaChart" | "area3DChart" => "area",
        "pieChart" | "pie3DChart" | "doughnutChart" => "pie",
        "scatterChart" => "scatter",
        _ => return None,
    };
    let fill = |node: Option<&Node>| node.and_then(|n| color::read(n, theme, map, None)).map(|(c, a)| color::css(c, a));
    let accent = |i: usize| theme.colors.get(&format!("accent{}", i % 6 + 1)).map(|c| color::css(*c, 1.0));
    let mut categories: Vec<String> = Vec::new();
    let mut drawn = false;
    let series: Vec<Value> = plot
        .children("ser")
        .take(SERIES_MAX)
        .enumerate()
        .map(|(i, ser)| {
            if categories.is_empty() {
                categories = spread(cache(ser.child("cat").or_else(|| ser.child("xVal"))));
            }
            let values = numbers(ser.child("val").or_else(|| ser.child("yVal")));
            drawn |= values.iter().any(Option::is_some);
            let xs = if kind == "scatter" { numbers(ser.child("xVal")) } else { Vec::new() };
            let color = fill(ser.path(&["spPr", "solidFill"])).or_else(|| fill(ser.path(&["spPr", "ln", "solidFill"]))).or_else(|| accent(i));
            let points: Vec<Value> = ser
                .children("dPt")
                .take(64)
                .filter_map(|p| Some(json!([p.child("idx")?.num("val")?, fill(p.path(&["spPr", "solidFill"]))?])))
                .collect();
            let name = cache(ser.child("tx")).into_iter().next().map(|p| p.1);
            json!({"name": name, "values": values, "xs": xs, "color": color, "points": points})
        })
        .collect();
    if !drawn {
        return None;
    }
    Some(json!({
        "type": kind,
        "horizontal": plot.child("barDir").and_then(|d| d.attr("val")) == Some("bar"),
        "grouping": plot.child("grouping").and_then(|g| g.attr("val")),
        "hole": plot.name == "doughnutChart",
        "title": chart.child("title").and_then(|t| t.find("rich")).map(Node::all_text),
        "categories": categories,
        "series": series,
        "palette": (0..6).filter_map(accent).collect::<Vec<_>>(),
        "legend": chart.child("legend").is_some(),
    }))
}
