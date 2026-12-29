//! La page « Ta semaine » : une phrase, sept jours et un seul conseil.

use super::{Align::*, BAR, BLANK, EDGE, INK, LEVELS, Page, Pen, SOFT, Screen, Spot, rect, training::Training, utc_minute};
use declic::{day::{civil, short_date}, exercise, history::SPAN, store, week::{self, Do}};
use std::collections::HashMap;
use windows::{Win32::Graphics::Direct2D::Common::*, core::Result};

#[derive(Default)]
pub struct Weekly {
    view: week::View,
    /// Semaine en cours ou à peine finie : elle a droit à un conseil.
    fresh: bool,
}

impl Screen {
    pub fn load_week(&mut self, monday: Option<i64>) {
        let today = self.today;
        let monday = monday.unwrap_or(week::latest(today));
        let end = (monday + 6).min(today);
        let days: Vec<i64> = (end - SPAN + 1..=end + 1).map(|d| utc_minute(d, 0)).collect();
        self.load_training();
        match store::history(&self.folder.join("journal.db"), self.layout, &days, end) {
            Ok((raw, first)) => {
                let first = first.map(super::local_day);
                self.weekly = Weekly { view: week::view(&raw, monday, today), fresh: monday >= week::latest(today) };
                self.around = [
                    first.filter(|f| *f < monday).map(|_| Page::Week(Some(monday - 7))),
                    (monday + 7 <= today).then_some(Page::Week(Some(monday + 7))),
                ];
            }
            Err(e) => self.error = Some(e),
        }
        let year = if civil(monday).0 != civil(today).0 { format!(" {}", civil(monday + 6).0) } else { String::new() };
        self.date = format!("Du {} au {}{year}", short_date(monday), short_date(monday + 6));
    }
}

pub fn draw(p: &mut Pen, w: &Weekly, t: &Training, today: i64, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    let v = &w.view;
    p.text(&v.headline, 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    p.text(&v.sub, 51.0, 124.0, 1100.0, 19.0, false, Left, SOFT)?;

    // Une grande touche par jour, posée sous sa colonne de mots.
    let top = v.days.iter().map(|d| d.sum.words).max().unwrap_or(0).max(1);
    for (i, d) in v.days.iter().enumerate() {
        let (x, width, floor) = (51.0 + i as f32 * 114.0, 104.0, 428.0);
        let written = d.sum.keys > 0;
        if written {
            let bar = 4.0 + 172.0 * d.sum.words as f32 / top as f32;
            p.boxed(rect(x, floor - bar, width, bar), 6.0, if d.sum.words == top { INK } else { BAR });
            if let Some(s) = d.speed() {
                p.text(&s.to_string(), x, floor - bar - 28.0, width, 17.0, true, Center, INK)?;
            }
        }
        let key = rect(x, 440.0, width, 44.0);
        let spot = Spot::Go(if d.from == today { Page::Today } else { Page::Day(d.from) });
        if written {
            p.boxed(D2D_RECT_F { top: key.top + 4.0, bottom: key.bottom + 4.0, ..key }, 7.0, if hover == Some(spot) { INK } else { EDGE });
            spots.push((rect(x, 215.0, width, 273.0), spot));
        }
        p.boxed(key, 7.0, if written { LEVELS[0].0 } else { BLANK });
        p.cap(&format!("{} {}", ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."][i], civil(d.from).2), key, 17.0, written, if written { INK } else { super::BLANK_INK })?;
    }
    if !v.figures.is_empty() {
        p.text("Hauteur : mots écrits. Chiffre : mots/min. Clique sur un jour pour le revoir.", 51.0, 502.0, 790.0, 15.0, false, Left, SOFT)?;
    }

    // Le conseil
    let x = 889.0;
    if w.fresh {
        p.text("Ton conseil", x, 193.0, 340.0, 21.0, true, Left, INK)?;
        p.rule(x, 231.0, 340.0);
        let d = &t.data;
        let goal = d.goal.as_ref().map(|g| (g, d.reached, Some(if g.daily { d.everyday.mean() } else { d.at_drill.mean() }).filter(|m| *m > 0)));
        let known = exercise::known(&d.daily, true) || exercise::known(&d.drills, false);
        let a = week::advice(v, goal, known, |vk| labels.get(&vk).cloned().unwrap_or("?".into()));
        let y = 243.0 + 6.0 + p.flow(&a.title, x, 243.0, 340.0, 24.0, true, INK)?;
        // Un objectif que les textes choisis ne travaillent pas : d'abord changer de langue.
        let away = !d.reached && t.away();
        p.text(if away { "Les textes en anglais ne le travaillent pas : passe d’abord en français." } else { &a.why }, x, y, 340.0, 17.0, false, Left, SOFT)?;
        let (name, spot) = match a.act {
            _ if away => ("Choisir la langue".to_string(), Spot::Go(Page::Train)),
            Do::Start(d) => (if d == exercise::Drill::Review { "Faire le bilan".into() } else { t.invite() }, Spot::Start(d)),
            Do::NextGoal => ("Objectif suivant".into(), Spot::NextGoal),
        };
        let r = rect(x, 440.0, 340.0, 46.0);
        p.action(&name, r, true, hover == Some(spot))?;
        spots.push((r, spot));
    } else {
        p.text("À retenir", x, 193.0, 340.0, 21.0, true, Left, INK)?;
        p.rule(x, 231.0, 340.0);
        let name = |t: &declic::history::Trend| super::training::capital(&exercise::Spot { first: t.first, second: t.second, space: false }.name(|vk| labels.get(&vk).cloned().unwrap_or("?".into())));
        let (title, why) = match (v.better.first(), v.stuck.first()) {
            (Some(b), _) => (format!("{} progressait.", name(b)), format!("{}\u{a0}ms, contre {}\u{a0}ms les 4 semaines d’avant.", b.now, b.before)),
            (_, Some(s)) => (format!("{} résistait.", name(s)), format!("{}\u{a0}ms en moyenne.", s.now)),
            _ => ("Rien de net.".into(), "Pas assez de détail par touche pour comparer cette semaine.".into()),
        };
        let y = 249.0 + p.flow(&title, x, 243.0, 340.0, 24.0, true, INK)?;
        p.text(&why, x, y, 340.0, 17.0, false, Left, SOFT)?;
    }

    for (i, (value, unit, compared)) in v.figures.iter().enumerate() {
        let x = 51.0 + i as f32 * 404.0;
        p.rule(x, 566.0, 370.0);
        let width = p.text(value, x, 580.0, 300.0, 34.0, true, Left, INK)?;
        p.text(unit, x + width + 10.0, 598.0, 200.0, 17.0, false, Left, SOFT)?;
        p.text(compared, x, 632.0, 360.0, 15.0, false, Left, SOFT)?;
    }
    Ok(())
}
