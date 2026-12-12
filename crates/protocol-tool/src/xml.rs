//! What Orbiter takes from the client's XML files (in `xml_assets_all.bundle`).

use std::collections::BTreeMap;

/// The NPCs' names by `npcId`: every `<ship>`'s, then the `<design>`s' (variants, some with
/// their own id) for ids no ship has.
pub fn npc_names(xml: &str) -> BTreeMap<u32, String> {
    let mut names = BTreeMap::new();
    for tag in ["ship", "design"] {
        for attributes in tags(xml, tag) {
            let (Some(id), Some(name)) = (
                attribute(attributes, "npcId"),
                attribute(attributes, "name"),
            ) else {
                continue;
            };
            let (Ok(id), name) = (id.parse(), name.trim()) else {
                continue;
            };
            if !name.is_empty() {
                names.entry(id).or_insert_with(|| name.to_owned());
            }
        }
    }
    names
}

/// The maps' names by id, from `maps-config.xml` (`<map id="…" name="…">`).
pub fn map_names(xml: &str) -> BTreeMap<u32, String> {
    (tags(xml, "map").into_iter())
        .filter_map(|attributes| {
            let id = attribute(attributes, "id")?.parse().ok()?;
            let name = attribute(attributes, "name")?.trim();
            (!name.is_empty()).then(|| (id, name.to_owned()))
        })
        .collect()
}

/// The maps drawn at another scale than 1 (`scaleFactor`: 0.5 a half size map, 2 a double
/// size one) by id, from `maps-config.xml`.
pub fn map_scales(xml: &str) -> BTreeMap<u32, f64> {
    (tags(xml, "map").into_iter())
        .filter_map(|attributes| {
            let id = attribute(attributes, "id")?.parse().ok()?;
            let scale: f64 = attribute(attributes, "scaleFactor")?.trim().parse().ok()?;
            (scale > 0.0 && scale != 1.0).then_some((id, scale))
        })
        .collect()
}

/// The NPCs (ids) on each map (id), from `spacemap-config.xml`'s `<npcs>`: `<map ref="…">` with
/// an `<npc id="…"/>` each (the space map's tooltip).
pub fn npc_spawns(xml: &str) -> BTreeMap<u32, Vec<u32>> {
    let Some(section) = xml
        .split_once("<npcs>")
        .and_then(|(_, rest)| rest.split_once("</npcs>"))
    else {
        return BTreeMap::new();
    };
    let section = without_comments(section.0);
    let mut spawns = BTreeMap::new();
    for block in section.split("</map>") {
        let Some(map) =
            (tags(block, "map").first()).and_then(|a| attribute(a, "ref")?.parse().ok())
        else {
            continue;
        };
        let npcs: &mut Vec<u32> = spawns.entry(map).or_default();
        for id in tags(block, "npc")
            .iter()
            .filter_map(|a| attribute(a, "id")?.parse().ok())
        {
            if !npcs.contains(&id) {
                npcs.push(id);
            }
        }
    }
    spawns.retain(|_, npcs| !npcs.is_empty());
    spawns
}

/// `xml` without its `<!-- … -->`.
fn without_comments(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        rest = rest[at..].split_once("-->").map_or("", |(_, after)| after);
    }
    out + rest
}

/// The attributes of every `<tag …>` in `xml`.
fn tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    (xml.match_indices(&open))
        .filter_map(|(at, _)| {
            let rest = &xml[at + open.len()..];
            (rest.starts_with(char::is_whitespace))
                .then(|| &rest[..rest.find('>').unwrap_or(rest.len())])
        })
        .collect()
}

/// The value of `name="…"` among a tag's attributes.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attributes;
    loop {
        let at = rest.find(&format!("{name}=\""))?;
        let before = rest[..at].chars().next_back();
        rest = &rest[at + name.len() + 2..];
        if before.is_none_or(char::is_whitespace) {
            return rest.split('"').next();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_npc_names() {
        let xml = r#"<game><ships>
            <ship comment="SaimonBoss" type="25" class="standart" npcId="17" name="Boss Saimon"
                  icon="npc_25">
                <designs>
                    <design comment="Boss Saimon" type="25" npcId="416" name="..::{ Boss Saimon }::.."/>
                    <design npcId="17" name="Not the ship's"/>
                </designs>
            </ship>
            <ship type="1" npcId="" name="No id"/>
            <shipyard npcId="3" name="Not a ship"/>
            <ship npcId="407" name="-=[ Missile-Storm ]=-" mynpcId="9"/>
        </ships></game>"#;
        let names = super::npc_names(xml);
        assert_eq!(names.len(), 3);
        assert_eq!(names[&17], "Boss Saimon");
        assert_eq!(names[&416], "..::{ Boss Saimon }::..");
        assert_eq!(names[&407], "-=[ Missile-Storm ]=-");
    }

    #[test]
    fn reads_npc_spawns() {
        let xml = r#"<spacemap>
    <maps><map ref="9"><npc id="99"/></map></maps>
    <npcs>
        <!-- 1-1 <map ref="77"><npc id="5"/></map> -->
        <map ref="1">
            <!-- -=[ Streuner ]=- -->
            <npc id="1"/>
            <npc id="152"/>
            <npc id="1"/>
        </map>
        <map ref="306"><npc id="176"/><npc id="x"/></map>
        <map ref="4"></map>
    </npcs>
</spacemap>"#;
        let spawns = super::npc_spawns(xml);
        assert_eq!(spawns.len(), 2);
        assert_eq!(
            (spawns[&1].as_slice(), spawns[&306].as_slice()),
            (&[1, 152][..], &[176][..])
        );
    }

    #[test]
    fn reads_map_names() {
        let xml = r#"<maps>
  <map id="666" starfield="star_dust_colors_cyan"/>
  <map id="1" name="1-1" groupSystemToolTip="1-1 - MMO" music="1">
    <level min="0" habitant="1" foreign="16"/>
  </map>
  <map id="51" name="GG α"><mapping id="2"/></map>
</maps>"#;
        let names = super::map_names(xml);
        assert_eq!(names.len(), 2);
        assert_eq!((names[&1].as_str(), names[&51].as_str()), ("1-1", "GG α"));
    }

    #[test]
    fn reads_map_scales() {
        let xml = r#"<maps>
  <map id="1" name="1-1" scaleFactor="1"/>
  <map id="16" name="4-4" scaleFactor="2"><x/></map>
  <map id="494" name="Fiesta I" scaleFactor="0.5" music="0"/>
  <map id="2" name="1-2"/>
</maps>"#;
        let scales = super::map_scales(xml);
        assert_eq!(
            scales.into_iter().collect::<Vec<_>>(),
            [(16, 2.0), (494, 0.5)]
        );
    }
}
