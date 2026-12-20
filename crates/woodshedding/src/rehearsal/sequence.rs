use super::*;

impl Set {
    pub fn from_cards(cards: impl IntoIterator<Item = Card>, loop_mode: LoopMode) -> Self {
        let mut set = Self {
            loop_mode,
            ..Self::default()
        };
        for card in cards {
            set.push(card);
        }
        set
    }

    pub fn ensure_card_ids(&mut self) {
        let _ = self.admit_card_ids();
    }

    fn check_card_ids(&self, allow_missing: bool) -> Result<(), String> {
        self.validate_passages()?;
        let mut seen = std::collections::HashSet::with_capacity(self.cards.len());
        for card in &self.cards {
            if !card.id.is_assigned() {
                if allow_missing {
                    continue;
                }
                return Err("Unassigned Card identity".into());
            }
            if !seen.insert(card.id) {
                return Err(format!("Duplicate Card identity {}", card.id.0));
            }
        }
        Ok(())
    }

    pub fn validate_card_ids(&self) -> Result<(), String> {
        self.check_card_ids(false)
    }

    pub fn admit_card_ids(&mut self) -> Result<(), String> {
        self.check_card_ids(true)?;
        for card in &mut self.cards {
            if !card.id.is_assigned() {
                card.id = CardId::fresh();
            }
        }
        Ok(())
    }

    pub fn copy_instructions_from(&mut self, source: &Set) -> Result<(), String> {
        let mut source = source.clone();
        source.admit_card_ids()?;
        let mut copy = self.clone();
        copy.admit_card_ids()?;
        let mut mapping = std::collections::HashMap::new();
        copy.cards.clear();
        for mut card in source.cards {
            let next = CardId::fresh();
            mapping.insert(card.id, next);
            card.id = next;
            copy.cards.push(card);
        }
        copy.transitions = source.transitions;
        for t in &mut copy.transitions {
            for id in [&mut t.pair.from, &mut t.pair.to] {
                *id = *mapping.entry(*id).or_insert_with(CardId::fresh);
            }
        }
        let mut arrangement = source.progression_arrangement;
        if let Some(saved) = &mut arrangement {
            for binding in &mut saved.alignment.cards {
                if !binding.card.is_assigned() {
                    return Err("Alignment has an unassigned Card identity".into());
                }
                let next = match mapping.get(&binding.card) {
                    Some(next) => *next,
                    None => {
                        let next = CardId::fresh();
                        mapping.insert(binding.card, next);
                        next
                    },
                };
                binding.card = next;
            }
        }
        copy.progression_arrangement = arrangement;
        copy.music = source.music;
        copy.cursor = source.cursor.min(copy.cards.len().saturating_sub(1));
        copy.loop_mode = source.loop_mode;
        *self = copy;
        Ok(())
    }

    pub fn index_of(&self, id: CardId) -> Option<usize> {
        if !id.is_assigned() {
            return None;
        }
        self.cards.iter().position(|card| card.id == id)
    }

    pub fn id_at(&self, index: usize) -> Option<CardId> {
        self.cards.get(index).map(|card| card.id)
    }

    pub fn cursor_id(&self) -> Option<CardId> {
        self.id_at(self.cursor.min(self.cards.len().saturating_sub(1)))
    }

    pub fn select_id(&mut self, id: CardId) -> bool {
        match self.index_of(id) {
            Some(index) => {
                self.cursor = index;
                true
            },
            None => false,
        }
    }

    pub fn card(&self, id: CardId) -> Option<&Card> {
        self.index_of(id).map(|index| &self.cards[index])
    }

    pub fn card_mut(&mut self, id: CardId) -> Option<&mut Card> {
        self.index_of(id).map(|index| &mut self.cards[index])
    }

    pub fn graph(&self) -> SetGraph {
        let nodes: Vec<SetGraphNode> = self
            .cards
            .iter()
            .enumerate()
            .map(|(index, card)| SetGraphNode {
                id: card.id,
                index,
                number: index + 1,
                label: card.label.clone(),
                kind: card.material.tag(),
            })
            .collect();
        let edges = nodes
            .windows(2)
            .map(|pair| SetGraphEdge {
                from: pair[0].id,
                to: pair[1].id,
                kind: SetGraphEdgeKind::Next,
            })
            .collect();
        SetGraph { nodes, edges }
    }

    pub fn push(&mut self, card: Card) {
        let id = CardId::fresh();
        self.cards.push(Card { id, ..card });
    }

    pub fn duplicate(&mut self, idx: usize) {
        if let Some(c) = self.cards.get(idx).cloned() {
            let id = CardId::fresh();
            self.cards.insert(idx + 1, Card { id, ..c });
        }
    }

    pub fn remove(&mut self, idx: usize) {
        if idx >= self.cards.len() {
            return;
        }
        self.cards.remove(idx);
        if self.cursor >= self.cards.len() {
            self.cursor = self.cards.len().saturating_sub(1);
        }
    }

    pub fn move_card(&mut self, idx: usize, dir: i32) {
        let target = idx as i32 + dir;
        if idx >= self.cards.len() || target < 0 || target as usize >= self.cards.len() {
            return;
        }
        let target = target as usize;
        self.cards.swap(idx, target);
        if self.cursor == idx {
            self.cursor = target;
        } else if self.cursor == target {
            self.cursor = idx;
        }
    }
}
