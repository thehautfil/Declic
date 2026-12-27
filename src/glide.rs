//! La barre sous la lettre à taper glisse jusqu'à la suivante, et ralentit en arrivant.
//! Purement visuel : l'heure des touches vient de Windows, pas du dessin.

/// Assez court pour être arrivée avant la touche suivante, même en tapant vite.
const LENGTH_MS: f64 = 110.0;
/// Plus loin, c'est un changement de ligne : la barre y va d'un coup.
const FAR: f32 = 120.0;

/// Place de la barre : gauche, haut, largeur.
pub type Bar = [f32; 3];

#[derive(Clone, Copy, Default)]
pub struct Glide(Option<(Bar, Bar, f64)>);

impl Glide {
    /// Où dessiner la barre à cet instant, en millisecondes, pour qu'elle rejoigne `to`.
    pub fn toward(&mut self, to: Bar, now: f64) -> Bar {
        let here = self.at(now);
        match (self.0, here) {
            (Some((_, aim, _)), _) if aim == to => {}
            // Une touche en plein mouvement : on repart de la place du moment, sans à-coup.
            (_, Some(from)) if from[1] == to[1] && (from[0] - to[0]).abs() <= FAR => self.0 = Some((from, to, now)),
            _ => self.0 = Some((to, to, now - LENGTH_MS)),
        }
        self.at(now).unwrap_or(to)
    }

    fn at(&self, now: f64) -> Option<Bar> {
        let (from, to, since) = self.0?;
        let left = 1.0 - ((now - since) / LENGTH_MS).clamp(0.0, 1.0) as f32;
        let done = 1.0 - left.powi(3);
        Some(if left == 0.0 { to } else { std::array::from_fn(|i| from[i] + (to[i] - from[i]) * done) })
    }

    /// Encore en mouvement : il faut une image de plus.
    pub fn moving(&self, now: f64) -> bool {
        self.0.is_some_and(|(from, to, since)| from != to && now - since < LENGTH_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glisse_et_ralentit() {
        let mut g = Glide::default();
        assert_eq!(g.toward([10.0, 5.0, 20.0], 0.0), [10.0, 5.0, 20.0], "la première fois, déjà en place");
        assert!(!g.moving(0.0));
        let x = |g: &mut Glide, t: f64| g.toward([40.0, 5.0, 10.0], t)[0];
        assert_eq!(x(&mut g, 1000.0), 10.0);
        let (a, b, c) = (x(&mut g, 1030.0), x(&mut g, 1060.0), x(&mut g, 1090.0));
        assert!(a - 10.0 > b - a && b - a > c - b && c < 40.0, "de moins en moins vite : {a} {b} {c}");
        assert!(g.moving(1090.0) && !g.moving(1110.0));
        assert_eq!(g.toward([40.0, 5.0, 10.0], 1110.0), [40.0, 5.0, 10.0]);
    }

    #[test]
    fn frappe_rapide_et_changement_de_ligne() {
        let mut g = Glide::default();
        g.toward([0.0, 0.0, 20.0], 0.0);
        g.toward([20.0, 0.0, 20.0], 200.0);
        let before = g.toward([20.0, 0.0, 20.0], 240.0)[0];
        assert_eq!(g.toward([40.0, 0.0, 20.0], 240.0)[0], before, "pas de saut quand une touche arrive en route");
        assert_eq!(g.toward([0.0, 64.0, 20.0], 250.0), [0.0, 64.0, 20.0], "autre ligne");
        g.toward([900.0, 64.0, 20.0], 400.0);
        assert_eq!(g.toward([51.0, 64.0, 20.0], 800.0)[0], 51.0, "retour au début");
        assert!(!g.moving(800.0));
    }
}
