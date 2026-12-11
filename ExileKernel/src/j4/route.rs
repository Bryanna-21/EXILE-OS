use crate::j4::{identity::{RouteId,Key},destination::Destination,ownership::Ownership};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RouteState{Reserved,Active,RecoveryRequired}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct RouteRecord{pub id:RouteId,pub source:Key,pub controller:Key,pub destination:Destination,pub owner:u32,pub ownership:Ownership,pub state:RouteState}
