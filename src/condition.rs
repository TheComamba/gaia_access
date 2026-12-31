use std::{fmt, marker::PhantomData};

/// A condition on the rows of the table `T`.
///
/// Conditions are created by the methods of [`Column`](crate::Column), such as [`lt`](crate::Column::lt), and
/// combined with [`and`](Condition::and) and [`or`](Condition::or). What is combined first stays together, so
/// `a.or(b).and(c)` means `(a OR b) AND c`.
///
/// ```
/// # mod gaia_source {
/// #     pub struct Table;
/// #     impl gaia_access::Table for Table {
/// #         const NAME: &'static str = "gaiadr3.gaia_source";
/// #     }
/// #     pub const PARALLAX: gaia_access::Column<Table, f64> = gaia_access::Column::new("parallax");
/// #     pub const HAS_RVS: gaia_access::Column<Table, bool> = gaia_access::Column::new("has_rvs");
/// # }
/// use gaia_source as gs;
///
/// let close_or_with_spectrum = gs::PARALLAX.gt(100.0).or(gs::HAS_RVS.eq(true));
/// ```
#[must_use = "a condition does nothing until it is passed to Query::filter"]
pub struct Condition<T> {
    expression: Expression,
    /// See the marker of [`Column`](crate::Column).
    marker: PhantomData<fn() -> T>,
}

#[derive(Clone, Debug)]
enum Expression {
    Comparison(String),
    /// A comparison that cannot be rendered, with the reason.
    Invalid(String),
    /// Conditions of the same kind are kept in one flat list, so that long chains do not nest deeply.
    And(Vec<Expression>),
    Or(Vec<Expression>),
}

impl<T> Condition<T> {
    pub(crate) fn new(adql: String) -> Self {
        Self::from_expression(Expression::Comparison(adql))
    }

    pub(crate) fn invalid(message: String) -> Self {
        Self::from_expression(Expression::Invalid(message))
    }

    fn from_expression(expression: Expression) -> Self {
        Condition {
            expression,
            marker: PhantomData,
        }
    }

    /// Both this condition and `other` are fulfilled.
    pub fn and(self, other: Condition<T>) -> Self {
        let mut terms = match self.expression {
            Expression::And(terms) => terms,
            single => vec![single],
        };
        match other.expression {
            Expression::And(others) => terms.extend(others),
            single => terms.push(single),
        }
        Self::from_expression(Expression::And(terms))
    }

    /// This condition, `other`, or both are fulfilled.
    pub fn or(self, other: Condition<T>) -> Self {
        let mut terms = match self.expression {
            Expression::Or(terms) => terms,
            single => vec![single],
        };
        match other.expression {
            Expression::Or(others) => terms.extend(others),
            single => terms.push(single),
        }
        Self::from_expression(Expression::Or(terms))
    }

    /// Appends the condition in ADQL, in parentheses. The error says why that is not possible.
    pub(crate) fn render(&self, adql: &mut String) -> Result<(), String> {
        self.expression.render(adql)
    }
}

impl Expression {
    fn render(&self, adql: &mut String) -> Result<(), String> {
        let (terms, operator) = match self {
            Expression::Comparison(comparison) => {
                adql.push('(');
                adql.push_str(comparison);
                adql.push(')');
                return Ok(());
            }
            Expression::Invalid(message) => return Err(message.clone()),
            Expression::And(terms) => (terms, " AND "),
            Expression::Or(terms) => (terms, " OR "),
        };
        adql.push('(');
        for (index, term) in terms.iter().enumerate() {
            if index > 0 {
                adql.push_str(operator);
            }
            term.render(adql)?;
        }
        adql.push(')');
        Ok(())
    }
}

// Derived implementations would require the same traits of T.
impl<T> Clone for Condition<T> {
    fn clone(&self) -> Self {
        Self::from_expression(self.expression.clone())
    }
}

impl<T> fmt::Debug for Condition<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Condition").field(&self.expression).finish()
    }
}
