//! Network egress of the model gateway (security.md §9, §11; M2 T2.2): address rules and the
//! one HTTP client every adapter uses.

mod address;
mod client;

pub use address::{Refused, classify};
pub use client::{
    EgressError, EgressLimits, EgressRules, HttpClient, HttpRequest, HttpResponse, Lookup, Method,
    SystemLookup,
};
