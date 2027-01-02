//! A practice or listening library is one record group. Capturing the
//! comparison, publishing it and verifying it must all use the same pair.
//! Policy and construction of the actual copy belong to each product.
#![forbid(unsafe_code)]

use domain_store::{
    Attached, DomainUse, RecordMere, Resident, Step,
    imports::{self, Check, Confirmed, Item, Location, Owner, Pair, Plan, Service},
};
use mere_records::keyed::Merging;
pub use mere_records::keyed::Records;

/// Keep this service alive while the trusted viewer can call the product.
///
/// # Errors
/// Returns the resident error if the owner worker cannot start.
pub fn serve<R, P>(used: DomainUse<R>, product: P) -> Result<Service, String>
where
    R: Merging + Clone + Send + Sync + 'static,
    P: Product,
{
    let endpoint = Resident::configured().endpoint;
    let service = Native {
        endpoint: endpoint.clone(),
        used,
        product,
    };
    imports::serve(
        endpoint,
        service.used.app,
        service.used.declaration.clone(),
        service,
    )
}

struct Native<R, P> {
    endpoint: String,
    used: DomainUse<R>,
    product: P,
}

impl<R: Merging + Clone + Send + Sync + 'static, P> Native<R, P> {
    fn libraries(&self, pair: Pair) -> Result<Libraries<Attached>, String> {
        if pair.source == pair.destination || pair.source.persona != pair.destination.persona {
            return Err("Choose two different libraries for the same persona.".into());
        }
        let at = |location: Location| -> Result<Attached, String> {
            let library = Attached::open_in(
                &self.used,
                self.endpoint.clone(),
                location.persona,
                location.home,
                None,
            )?;
            if library.location()? != location {
                return Err("The selected library changed.".into());
            }
            Ok(library)
        };
        Ok(Libraries {
            pair,
            source: at(pair.source)?,
            destination: at(pair.destination)?,
        })
    }
}

impl<R: Merging + Clone + Send + Sync + 'static, P: Product> Owner for Native<R, P> {
    fn catalog(&mut self, pair: Pair) -> Result<Vec<Item>, String> {
        self.libraries(pair)?.catalog(&self.product)
    }

    fn plan(&mut self, pair: Pair, key: &str, selected: &[String]) -> Result<Plan, String> {
        self.libraries(pair)?.plan(&self.product, key, selected)
    }

    fn install(&mut self, pair: Pair, plan: &Plan, check: Check) -> Result<Confirmed, String> {
        self.libraries(pair)?.install(&self.product, plan, check)
    }
}

pub trait Product: Send + 'static {
    type Copy;

    /// List the items available to this owner in the admitted source.
    ///
    /// # Errors
    /// Reject an unreadable record group rather than listing a partial snapshot.
    fn catalog(&self, original: &Records) -> Result<Vec<Item>, String>;

    /// The guard fills in Plan.destination; the version identifies only
    /// the source content and chosen dependencies, not unrelated work.
    ///
    /// # Errors
    /// Reject a missing dependency, invalid selection or unsafe transfer.
    fn prepare<M: RecordMere>(
        &self,
        source: &M,
        original: &Records,
        key: &str,
        choices: &[String],
        pair: Pair,
    ) -> Result<(Plan, Self::Copy), String>;

    /// Shared libraries normally admit additions only. A recorder can
    /// prove an append to its current manifest and link index without
    /// changing any existing phrase, layer, active selection or edit.
    ///
    /// # Errors
    /// Reject malformed inputs even if a prefix appears to match.
    fn extends(&self, _key: &str, _before: &Records, _after: &Records) -> Result<bool, String> {
        Ok(false)
    }

    /// Validate the complete new group. Call the guard before storing any
    /// body. The guard also runs inside every attempted record write.
    ///
    /// # Errors
    /// Stop on failed validation, revoked access or an unverified body.
    fn append<M: RecordMere + Clone + 'static>(
        &self,
        copy: Self::Copy,
        destination: &M,
        records: &mut Records,
        guard: &dyn Fn() -> Result<(), String>,
    ) -> Result<Confirmed, String>;
}

pub struct Libraries<M> {
    pub pair: Pair,
    pub source: M,
    pub destination: M,
}

struct Reviewed<C> {
    plan: Plan,
    copy: C,
    original: Records,
    before: Option<Records>,
}

const MOVED: &str = "The library changed. Review the item again.";

fn read(library: &impl RecordMere) -> Result<Option<Records>, String> {
    let mut lines = library.lines()?;
    match lines.as_mut_slice() {
        [] => Ok(None),
        [line] if !line.retired && line.heads.len() == 1 => Ok(line.heads.pop()),
        _ => Err("Resolve this library’s versions before copying.".into()),
    }
}

impl<M: RecordMere + Clone + 'static> Libraries<M> {
    /// Read only the source catalog after checking both locations.
    ///
    /// # Errors
    /// Requires two readable libraries without outstanding conflicts.
    pub fn catalog(&self, product: &impl Product) -> Result<Vec<Item>, String> {
        read(&self.destination)?;
        product.catalog(&read(&self.source)?.unwrap_or_default())
    }

    fn review<P: Product>(
        &self,
        product: &P,
        key: &str,
        choices: &[String],
    ) -> Result<Reviewed<P::Copy>, String> {
        let original = read(&self.source)?.ok_or(MOVED)?;
        let before = read(&self.destination)?;
        let (mut plan, copy) = product.prepare(&self.source, &original, key, choices, self.pair)?;
        let mark = before.as_ref().map(Records::canonical);
        plan.destination = digest(&(self.pair, mark))?;
        Ok(Reviewed {
            plan,
            copy,
            original,
            before,
        })
    }

    /// Preview the chosen dependencies against the exact destination state.
    ///
    /// # Errors
    /// Refuses invalid choices and unsettled versions.
    pub fn plan(
        &self,
        product: &impl Product,
        key: &str,
        choices: &[String],
    ) -> Result<Plan, String> {
        Ok(self.review(product, key, choices)?.plan)
    }

    /// Rebuild the comparison, authorize every write, then confirm the saved records.
    ///
    /// # Errors
    /// A failed read-back can mean the copy was saved. Check before retrying.
    pub fn install(
        &self,
        product: &impl Product,
        plan: &Plan,
        check: Check,
    ) -> Result<Confirmed, String> {
        let review = self.review(product, &plan.item.key, &plan.selected)?;
        if *plan != review.plan {
            return Err(MOVED.into());
        }
        let Reviewed {
            original,
            before,
            copy,
            ..
        } = review;
        let source = self.source.clone();
        let authorized = move || {
            if read(&source)?.as_ref() != Some(&original) {
                return Err(MOVED.into());
            }
            check()
        };
        let mut records = before.clone().unwrap_or_default();
        let guard = || {
            if read(&self.destination)? != before {
                return Err(MOVED.into());
            }
            authorized()
        };
        let result = product.append(copy, &self.destination, &mut records, &guard)?;
        if let Some(held) = &before {
            for (key, value) in &held.0 {
                if records.0.get(key) != Some(value) && !product.extends(key, held, &records)? {
                    return Err("A copy cannot replace existing work.".into());
                }
            }
        }
        let wanted = records.clone();
        self.destination.update(Box::new(move |lines| {
            let unchanged = match (lines, &before) {
                ([], None) => true,
                ([line], Some(held)) => {
                    !line.retired && line.heads.as_slice() == std::slice::from_ref(held)
                },
                _ => false,
            };
            if !unchanged {
                return Err(MOVED.into());
            }
            authorized()?;
            Ok(Step::Together(wanted.clone()))
        }))?;
        let confirmed = read(&self.destination)
            .map_err(|reason| format!("Written, but confirmation failed: {reason}"))?;
        if confirmed.as_ref() != Some(&records) {
            return Err(
                "Written, but the library changed before confirmation. Check the destination."
                    .into(),
            );
        }
        Ok(result)
    }
}

/// Fingerprint a stable, ordered owner description.
///
/// # Errors
/// Returns an error if this evidence cannot be serialized.
pub fn digest(value: &impl serde::Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

pub fn label(text: &str, fallback: &str) -> String {
    let single = text.replace(char::is_control, " ");
    match single.trim() {
        "" => fallback.to_string(),
        name => name.to_string(),
    }
}

/// Normalize the explicit selection to stable review order.
///
/// # Errors
/// Reject unavailable or repeated keys, including stale attachment choices.
pub fn choices(available: &[Item], selected: &[String]) -> Result<Vec<String>, String> {
    let mut keys: Vec<_> = available
        .iter()
        .filter(|option| selected.contains(&option.key))
        .map(|option| option.key.clone())
        .collect();
    keys.sort();
    if keys.len() != selected.len() {
        return Err("An option is unavailable or repeated. Review the item again.".into());
    }
    Ok(keys)
}
