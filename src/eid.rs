use core::convert::TryFrom;
use core::convert::TryInto;
use core::fmt;
use serde::de::{SeqAccess, Visitor};
use serde::ser::{SerializeSeq, Serializer};
use serde::{Deserialize, Deserializer, Serialize, de};
use thiserror::Error;

/******************************
 *
 * Endpoint ID
 *
 ******************************/

const ENDPOINT_URI_SCHEME_DTN: u8 = 1;
const ENDPOINT_URI_SCHEME_IPN: u8 = 2;

#[deprecated(note = "Please use EndpointID::none() instead")]
pub const DTN_NONE: EndpointID = EndpointID::DtnNone(ENDPOINT_URI_SCHEME_DTN, 0);

/// The scheme-specific part of an `ipn` EID (RFC 9758): a Fully-Qualified
/// Node Number (FQNN), whose most significant 32 bits are the Allocator
/// Identifier and least significant 32 bits the Node Number, and a Service
/// Number. With the Default Allocator (0) the FQNN is the Node Number, as
/// before RFC 9758.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IpnAddress(u64, u64);

/// The Node Number that, with the Default Allocator, names the LocalNode
/// (RFC 9758 §3.4.2): written `ipn:!.<service>`.
pub const IPN_LOCAL_NODE: u32 = u32::MAX;

impl IpnAddress {
    /// `node` is a Fully-Qualified Node Number (a plain Node Number for the
    /// Default Allocator).
    pub fn new(node: u64, service: u64) -> IpnAddress {
        IpnAddress(node, service)
    }
    /// The three-component form: `ipn:<allocator>.<node>.<service>`.
    pub fn with_allocator(allocator: u32, node: u32, service: u64) -> IpnAddress {
        IpnAddress(((allocator as u64) << 32) | node as u64, service)
    }
    /// The Fully-Qualified Node Number.
    pub fn node_number(&self) -> u64 {
        self.0
    }
    pub fn service_number(&self) -> u64 {
        self.1
    }
    /// The Allocator Identifier (0: the Default Allocator).
    pub fn allocator(&self) -> u32 {
        (self.0 >> 32) as u32
    }
    /// The Node Number within its Allocator's.
    pub fn node(&self) -> u32 {
        self.0 as u32
    }
    /// The LocalNode (RFC 9758 §3.4.2): never to leave the node.
    pub fn is_local_node(&self) -> bool {
        self.allocator() == 0 && self.node() == IPN_LOCAL_NODE
    }
}

impl fmt::Display for IpnAddress {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.is_local_node() {
            write!(f, "!.{}", self.1)
        } else if self.allocator() != 0 {
            write!(f, "{}.{}.{}", self.allocator(), self.node(), self.1)
        } else {
            write!(f, "{}.{}", self.0, self.1)
        }
    }
}

/// RFC 9758 §6.1: two elements `[FQNN, service]` for the Default Allocator
/// (RECOMMENDED), three `[allocator, node, service]` for any other.
impl Serialize for IpnAddress {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.allocator() == 0 {
            let mut seq = serializer.serialize_seq(Some(2))?;
            seq.serialize_element(&self.0)?;
            seq.serialize_element(&self.1)?;
            seq.end()
        } else {
            let mut seq = serializer.serialize_seq(Some(3))?;
            seq.serialize_element(&self.allocator())?;
            seq.serialize_element(&self.node())?;
            seq.serialize_element(&self.1)?;
            seq.end()
        }
    }
}

/// RFC 9758 §6.2: either encoding, the same EID.
impl<'de> Deserialize<'de> for IpnAddress {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct IpnVisitor;
        impl<'de> Visitor<'de> for IpnVisitor {
            type Value = IpnAddress;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an ipn address: [fqnn, service] or [allocator, node, service]")
            }
            fn visit_seq<V>(self, mut seq: V) -> Result<IpnAddress, V::Error>
            where
                V: SeqAccess<'de>,
            {
                let first: u64 = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let second: u64 = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(1, &self))?;
                match seq.next_element::<u64>()? {
                    None => Ok(IpnAddress(first, second)),
                    Some(service) => {
                        let (allocator, node) = (u32::try_from(first), u32::try_from(second));
                        match (allocator, node, seq.next_element::<de::IgnoredAny>()?) {
                            (Ok(a), Ok(n), None) => Ok(IpnAddress::with_allocator(a, n, service)),
                            (_, _, Some(_)) => Err(de::Error::invalid_length(4, &self)),
                            _ => Err(de::Error::custom(
                                "an allocator or node number of 2^32 or more",
                            )),
                        }
                    }
                }
            }
        }
        deserializer.deserialize_seq(IpnVisitor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct DtnAddress(String);

impl DtnAddress {
    pub fn new(node: &str, service: &str) -> DtnAddress {
        DtnAddress(format!("//{}/{}", node, service))
    }
    pub fn node_name(&self) -> &str {
        // empty for malformed addresses, these are rejected by EndpointID::validate
        self.0.split('/').nth(2).unwrap_or_default()
    }
    pub fn service_name(&self) -> Option<&str> {
        self.0.splitn(4, '/').nth(3).filter(|&s| !s.is_empty())
    }
    pub fn is_non_singleton(&self) -> bool {
        self.service_name().unwrap_or_default().starts_with('~')
    }
    pub fn is_singleton(&self) -> bool {
        !self.service_name().unwrap_or_default().starts_with('~')
    }
}
impl fmt::Display for DtnAddress {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Error, Debug, Clone, PartialEq)]
pub enum EndpointIdError {
    #[error("scheme not found")]
    SchemeMissing,
    #[error("scheme not matching, found `{0}` expected `{1}`")]
    SchemeMismatch(u8, u8),
    #[error("unknown address scheme `{0}`")]
    UnknownScheme(String),
    #[error("invalid node number `{0}` for ipn address")]
    InvalidNodeNumber(u64),
    #[error("wrong number of fields for ipn address, found `{0}` expected `2` or `3`")]
    WrongNumberOfFieldsInIpn(usize),
    #[error("invalid service endpoint `{0}`")]
    InvalidService(String),
    #[error("none endpoint can not have a service")]
    NoneHasNoService,
    #[error("none endpoint must have service number 0")]
    NoneNotZero,
    #[error("malformed address url")]
    InvalidUrlFormat,
    #[error("dtn://none is not a valid host, dtn:none is the none endpoint")]
    NoneNotValidHost,
    #[error("could not parse node/service number in ipn address: `{0}`")]
    CouldNotParseNumber(#[from] core::num::ParseIntError),
    #[error("unknown endpoint id error")]
    Unknown,
}
/// Represents an endpoint in various addressing schemes.
///
/// Either the *none* endpoint, a dtn one or an ipn endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
//#[serde(untagged)]
pub enum EndpointID {
    Dtn(u8, DtnAddress), // Order of probable occurence, serde tries decoding in untagged enums in this order
    DtnNone(u8, u8),
    Ipn(u8, IpnAddress),
}

// manual implementation not really faster
impl Serialize for EndpointID {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut seq = serializer.serialize_seq(Some(2))?;
        match self {
            EndpointID::Dtn(eid_type, name) => {
                seq.serialize_element(&eid_type)?;
                //seq.serialize_element(&format!("//{}", name))?;
                //seq.serialize_element(&["//", name].join(""))?;
                seq.serialize_element(&name)?;
            }
            EndpointID::DtnNone(eid_type, name) => {
                seq.serialize_element(&eid_type)?;
                seq.serialize_element(&name)?;
            }
            EndpointID::Ipn(eid_type, ipnaddr) => {
                seq.serialize_element(&eid_type)?;
                seq.serialize_element(&ipnaddr)?;
            }
        }

        seq.end()
    }
}
impl<'de> Deserialize<'de> for EndpointID {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EndpointIDVisitor;

        impl<'de> Visitor<'de> for EndpointIDVisitor {
            type Value = EndpointID;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("EndpointID")
            }

            fn visit_seq<V>(self, mut seq: V) -> Result<Self::Value, V::Error>
            where
                V: SeqAccess<'de>,
            {
                let eid_type: u8 = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?;
                if eid_type == ENDPOINT_URI_SCHEME_DTN {
                    match seq
                        .next_element::<DtnSsp>()?
                        .ok_or_else(|| de::Error::invalid_length(1, &self))?
                    {
                        DtnSsp::Name(name) => {
                            // This is a dtn address
                            let eid = EndpointID::Dtn(eid_type, DtnAddress(name));
                            eid.validate().map_err(de::Error::custom)?;
                            Ok(eid)
                        }
                        // This is the dtn:none endpoint
                        DtnSsp::None(0) => Ok(EndpointID::DtnNone(eid_type, 0)),
                        DtnSsp::None(code) => Err(de::Error::invalid_value(
                            de::Unexpected::Unsigned(code),
                            &"value for dtn:none must be 0",
                        )),
                    }
                } else if eid_type == ENDPOINT_URI_SCHEME_IPN {
                    let mut ipnaddr: IpnAddress = seq
                        .next_element()?
                        .ok_or_else(|| de::Error::invalid_length(1, &self))?;
                    if ipnaddr.node_number() == 0 && ipnaddr.service_number() != 0 {
                        // RFC 9758 §3.4.1: “Any ipn URI with a zero (0) Allocator Identifier and a zero (0) Node Number, but a non-zero Service Number component, is invalid.
                        // Such ipn URIs MUST NOT be composed, and processors of such ipn URIs MUST consider them as the Null ipn URI.”
                        ipnaddr = IpnAddress::new(0, 0);
                    }
                    if let Ok(ipn) = ipnaddr.try_into() {
                        // Conversion can fail as validation happens within function
                        Ok(ipn)
                    } else {
                        Err(de::Error::invalid_value(
                            de::Unexpected::StructVariant,
                            &self,
                        ))
                    }
                } else {
                    Err(de::Error::invalid_value(
                        de::Unexpected::Unsigned(eid_type.into()),
                        &self,
                    ))
                }
            }
        }

        deserializer.deserialize_any(EndpointIDVisitor)
    }
}

/// Scheme specific part of a dtn endpoint, decoded without an intermediate cbor value
enum DtnSsp {
    Name(String),
    None(u64),
}

impl<'de> Deserialize<'de> for DtnSsp {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct DtnSspVisitor;

        impl Visitor<'_> for DtnSspVisitor {
            type Value = DtnSsp;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("dtn address or 0 for dtn:none")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(DtnSsp::Name(v.to_owned()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(DtnSsp::Name(v))
            }
            // negative integers are rejected by the default implementations
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(DtnSsp::None(v))
            }
        }

        deserializer.deserialize_any(DtnSspVisitor)
    }
}

impl Default for EndpointID {
    fn default() -> Self {
        EndpointID::DtnNone(ENDPOINT_URI_SCHEME_DTN, 0)
    }
}
impl EndpointID {
    /// Default returns a `dtn:none` endpoint
    pub fn new() -> EndpointID {
        Default::default()
    }
    /// Create a new EndpointID with dtn addressing scheme
    ///
    /// This can either be a host id such as `dtn://node1/` or
    /// include an application agents endpoint, e.g., `dtn://node1/endpoint1`
    /// or for non-singletons `dtn://group1/~endpoint1`
    pub fn with_dtn(host_with_endpoint: &str) -> Result<EndpointID, EndpointIdError> {
        let host_string = if host_with_endpoint.starts_with("//") {
            host_with_endpoint.to_owned()
        } else {
            format!("//{}", host_with_endpoint)
        };
        let host_string = if host_string[2..].contains('/') {
            host_string
        } else {
            // add trailing slash for node IDs
            format!("{}/", host_string)
        };
        let eid = EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress(host_string));
        if let Err(err) = eid.validate() {
            Err(err)
        } else {
            Ok(eid)
        }
    }
    /// Create a new 'dtn:none' endpoint
    ///
    /// This is the same as `DTN_NONE`    
    pub const fn none() -> EndpointID {
        EndpointID::DtnNone(ENDPOINT_URI_SCHEME_DTN, 0)
    }

    /// Create a new EndpointID with ipn addressing scheme
    ///
    /// This can either be a host id such as 'ipn:23.0' or
    /// include an application agents endpoint, e.g., 'ipn:23.42'
    ///
    /// **host must be > 0**
    pub fn with_ipn(host: u64, endpoint: u64) -> Result<EndpointID, EndpointIdError> {
        let addr = IpnAddress::new(host, endpoint);
        let eid = EndpointID::Ipn(ENDPOINT_URI_SCHEME_IPN, addr);
        if let Err(err) = eid.validate() {
            Err(err)
        } else {
            Ok(eid)
        }
    }

    /// Generate a new Endpoint ID from existing one with a specific service endpoint
    ///
    /// Keeps scheme and host specific parts from original eid.
    ///
    /// # Examples
    ///
    /// ```
    /// use bp7::eid::*;
    ///
    /// // For ipn addresses
    ///
    /// let ipn_addr_1 = EndpointID::with_ipn(23, 42).unwrap();
    /// let ipn_addr_2 = EndpointID::with_ipn(23, 7).unwrap();
    ///
    /// assert_eq!(ipn_addr_1, ipn_addr_2.new_endpoint("42").unwrap());
    /// assert_eq!(ipn_addr_1.node_id(), Some("ipn:23.0".to_string()));
    ///
    /// let ipn_addr_1 = EndpointID::with_ipn(23, 42).unwrap();    
    ///
    /// assert!(ipn_addr_1.new_endpoint("-42").is_err());  
    ///
    /// // For dtn addresses
    /// let dtn_addr_1 = EndpointID::with_dtn( "//node1/incoming").unwrap();
    /// let dtn_addr_2 = EndpointID::with_dtn( "//node1/inbox").unwrap();
    ///
    /// assert_eq!(dtn_addr_1, dtn_addr_2.new_endpoint("incoming").unwrap());
    /// assert_eq!(dtn_addr_1.node_id(), Some("dtn://node1/".to_string()));
    ///
    /// // For non endpoint this is not possible
    ///
    /// let dtn_addr_none = EndpointID::none();    
    ///
    /// assert!(dtn_addr_none.new_endpoint("incoming").is_err());    
    ///    
    /// ```
    pub fn new_endpoint(&self, ep: &str) -> Result<EndpointID, EndpointIdError> {
        match self {
            EndpointID::DtnNone(_, _) => Err(EndpointIdError::NoneHasNoService),
            EndpointID::Dtn(_, _) => format!("dtn://{}/{}", self.node().unwrap(), ep).try_into(),
            EndpointID::Ipn(_, ipnaddr) => {
                if let Ok(number) = ep.trim().parse::<u64>() {
                    EndpointID::with_ipn(ipnaddr.node_number(), number)
                } else {
                    Err(EndpointIdError::InvalidService(ep.to_owned()))
                }
            }
        }
    }

    pub fn scheme(&self) -> String {
        match self {
            EndpointID::DtnNone(_, _) => "dtn".to_string(),
            EndpointID::Dtn(_, _) => "dtn".to_string(),
            EndpointID::Ipn(_, _) => "ipn".to_string(),
        }
    }
    pub fn scheme_specific_part_dtn(&self) -> Option<String> {
        match self {
            EndpointID::Dtn(_, ssp) => Some(ssp.to_string()),
            _ => None,
        }
    }
    pub fn scheme_specific_part_ipn(&self) -> Option<IpnAddress> {
        match self {
            EndpointID::Ipn(_, ssp) => Some(ssp.to_owned()),
            _ => None,
        }
    }
}

impl fmt::Display for EndpointID {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            EndpointID::Ipn(_, ssp) => write!(f, "ipn:{}", ssp),
            EndpointID::Dtn(_, ssp) => write!(f, "dtn:{}", ssp),
            EndpointID::DtnNone(_, _) => f.write_str("dtn:none"),
        }
    }
}

impl EndpointID {
    /// Returns the plain node name without URL scheme
    pub fn node(&self) -> Option<String> {
        match self {
            EndpointID::DtnNone(_, _) => None,
            EndpointID::Dtn(_, eid) => Some(eid.node_name().to_owned()),
            EndpointID::Ipn(_, addr) => Some(addr.node_number().to_string()),
        }
    }
    /// Returns the node name including URL scheme
    pub fn node_id(&self) -> Option<String> {
        match self {
            EndpointID::DtnNone(_, _) => None,
            EndpointID::Ipn(_, ssp) => Some(format!(
                "{}:{}",
                self.scheme(),
                IpnAddress(ssp.node_number(), 0)
            )),
            EndpointID::Dtn(_, ssp) => Some(format!("{}://{}/", self.scheme(), ssp.node_name())),
        }
    }

    pub fn is_node_id(&self) -> bool {
        match self {
            EndpointID::DtnNone(_, _) => false,
            EndpointID::Dtn(_, eid) => eid.service_name().is_none(),
            EndpointID::Ipn(_, addr) => addr.service_number() == 0,
        }
    }
    pub fn service_name(&self) -> Option<String> {
        match self {
            EndpointID::DtnNone(_, _) => None,
            EndpointID::Dtn(_, eid) => eid.service_name().map(|n| n.to_owned()),
            EndpointID::Ipn(_, addr) => {
                if addr.service_number() == 0 {
                    None
                } else {
                    Some(addr.service_number().to_string())
                }
            }
        }
    }
    /// Check whether the EndpointID service name starts with '~'
    pub fn is_non_singleton(&self) -> bool {
        match self {
            EndpointID::DtnNone(_, _) => false,
            EndpointID::Dtn(_, eid) => eid.is_non_singleton(),
            EndpointID::Ipn(_, _addr) => false,
        }
    }

    pub fn validate(&self) -> Result<(), EndpointIdError> {
        match self {
            EndpointID::Dtn(code, addr) => {
                if *code != ENDPOINT_URI_SCHEME_DTN {
                    Err(EndpointIdError::SchemeMismatch(
                        *code,
                        ENDPOINT_URI_SCHEME_DTN,
                    ))
                } else if !addr.0.starts_with("//") || addr.node_name().is_empty() {
                    // dtn addresses must be of the form //node-name/demux
                    Err(EndpointIdError::InvalidUrlFormat)
                } else {
                    Ok(())
                }
            }
            EndpointID::Ipn(code, addr) => {
                if *code != ENDPOINT_URI_SCHEME_IPN {
                    Err(EndpointIdError::SchemeMismatch(
                        *code,
                        ENDPOINT_URI_SCHEME_IPN,
                    ))
                } else if addr.node_number() == 0 && addr.service_number() != 0 {
                    // Reject ipn:0.<nonzero> in validate. They should be treated by serialization and deserialization as the Null ipn
                    Err(EndpointIdError::InvalidNodeNumber(addr.node_number()))
                } else if addr.node_number() == 0 && addr.service_number() == 0 {
                    // ipn:0.0 is valid since RFC 9758 and identifies a unreachable resource
                    Ok(())
                } else {
                    Ok(())
                }
            }
            EndpointID::DtnNone(code, addr) => {
                if *code != ENDPOINT_URI_SCHEME_DTN {
                    Err(EndpointIdError::SchemeMismatch(
                        *code,
                        ENDPOINT_URI_SCHEME_DTN,
                    ))
                } else if *addr != 0 {
                    Err(EndpointIdError::NoneNotZero)
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// Load EndpointID from URL string.
///
/// Support for ipn and dtn schemes.
impl TryFrom<&str> for EndpointID {
    type Error = EndpointIdError;
    fn try_from(item: &str) -> Result<Self, Self::Error> {
        let items: Vec<&str> = item.splitn(2, ':').collect();
        if items.len() != 2 {
            return Err(EndpointIdError::InvalidUrlFormat);
        }
        match items[0] {
            "dtn" => {
                let ssp = items[1];
                if ssp == "none" {
                    return Ok(EndpointID::none());
                }
                //let mut host = format!("{}{}", host, u.path());
                /*if items[1].ends_with('/') {
                    items[1].truncate(host.len() - 1);
                }*/
                if !ssp.starts_with("//") {
                    return Err(EndpointIdError::InvalidUrlFormat);
                }
                if ssp == "//none" {
                    return Err(EndpointIdError::NoneNotValidHost);
                }

                EndpointID::with_dtn(ssp)
            }
            "ipn" => {
                // RFC 9758 §4: [<allocator>.]<node>.<service>, or !.<service>
                // for the LocalNode.
                let fields: Vec<&str> = items[1].split('.').collect();
                let addr = match fields.as_slice() {
                    ["!", service] => IpnAddress::new(IPN_LOCAL_NODE as u64, service.parse()?),
                    [node, service] => IpnAddress::new(node.parse()?, service.parse()?),
                    [allocator, node, service] => {
                        let (allocator, node): (u32, u32) = (allocator.parse()?, node.parse()?);
                        IpnAddress::with_allocator(allocator, node, service.parse()?)
                    }
                    _ => return Err(EndpointIdError::WrongNumberOfFieldsInIpn(fields.len())),
                };
                EndpointID::with_ipn(addr.node_number(), addr.service_number())
            }
            _ => Err(EndpointIdError::UnknownScheme(items[0].to_owned())),
        }
    }
}

impl TryFrom<String> for EndpointID {
    type Error = EndpointIdError;
    fn try_from(item: String) -> Result<Self, Self::Error> {
        EndpointID::try_from(item.as_str())
    }
}
impl TryFrom<IpnAddress> for EndpointID {
    type Error = EndpointIdError;
    fn try_from(item: IpnAddress) -> Result<Self, Self::Error> {
        EndpointID::with_ipn(item.node_number(), item.service_number())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_case::test_case;

    #[test_case("node1" => EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress("//node1/".into())))]
    #[test_case("node1/incoming" => EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress("//node1/incoming".into())))]
    fn create_with_dtn_tests(input: &str) -> EndpointID {
        /*assert_eq!(
            EndpointID::with_dtn(input).unwrap(),
            EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress(format!("//{}", input)))
        );*/
        EndpointID::with_dtn(input).unwrap()
    }

    #[test_case("dtn://n1/incoming" => "dtn://n1/incoming" ; "when using fully qualified dtn endpoint")]
    #[test_case("dtn://n1/incoming/" => "dtn://n1/incoming/" ; "when containing tail slash")]
    #[test_case("dtn://n1/" => "dtn://n1/" ; "when providing node eid")]
    #[test_case("dtn:n1/incoming" => panics "" ; "when skipping double slash for dtn")]
    #[test_case("dtn//n1/incoming" => panics "" ; "when missing URL scheme separator")]
    #[test_case("n1/incoming" => panics "" ; "when missing URL scheme")]
    #[test_case("ipn:23.42" => "ipn:23.42" ; "when using valid ipn endpoint")]
    #[test_case("ipn:23.0" => "ipn:23.0" ; "when using service number 0")]
    #[test_case("ipn://23.42" => panics "" ; "when adding invalid double slash for ipn")]
    #[test_case("ipn:23.data" => panics "" ; "when providing string as service number in ipn")]
    #[test_case("ipn:0.42" => panics "" ; "when using node number 0 in ipn")]
    #[test_case("dtn:none" => "dtn:none" ; "when using none endpoint")]
    #[test_case("dtn:n1/" => panics "" ; "when using dtn endpoint without double slash")]
    #[test_case("dtn:none" => EndpointID::none().to_string() ; "when providing node eid and constructed none")]
    fn from_str_tests(input_str: &str) -> String {
        EndpointID::try_from(input_str).unwrap().to_string()
    }

    #[test_case(EndpointID::DtnNone(1, 0) => true)]
    #[test_case(EndpointID::DtnNone(0, 0) => false)]
    #[test_case(EndpointID::DtnNone(1, 1) => false)]
    #[test_case(EndpointID::Ipn(ENDPOINT_URI_SCHEME_IPN, IpnAddress::new(23, 42)) => true)]
    #[test_case(EndpointID::Ipn(ENDPOINT_URI_SCHEME_DTN, IpnAddress::new(23, 42)) => false)]
    #[test_case(EndpointID::Ipn(ENDPOINT_URI_SCHEME_IPN, IpnAddress::new(0, 0)) => true)]
    fn validate_test(eid: EndpointID) -> bool {
        eid.validate().is_ok()
    }
    #[test_case("ipn:1.0".try_into().unwrap() => true ; "when providing ipn node id")]
    #[test_case("ipn:1.1".try_into().unwrap() => false ; "when providing full ipn address")]
    #[test_case("dtn://node1".try_into().unwrap() => true ; "when providing dtn node id")]
    #[test_case("dtn://node1/incoming".try_into().unwrap() => false ; "when providing full dtn address")]
    #[test_case("dtn:none".try_into().unwrap() => false ; "when providing none endpoint")]
    fn is_node_id_tests(eid: EndpointID) -> bool {
        eid.is_node_id()
    }

    #[test_case("ipn:1.0".try_into().unwrap() => Some("1".to_string()))]
    #[test_case("dtn://node1/incoming".try_into().unwrap() => Some("node1".to_string()))]
    #[test_case("dtn://node1".try_into().unwrap() => Some("node1".to_string()))]
    #[test_case("dtn://home_net/~tele/sensors/temperature".try_into().unwrap() => Some("home_net".to_string()))]
    fn node_part_tests(eid: EndpointID) -> Option<String> {
        eid.node()
    }

    #[test_case("dtn://node1/incoming".try_into().unwrap() => Some("incoming".to_string()))]
    #[test_case("dtn://node1".try_into().unwrap() => None)]
    #[test_case("dtn://node_group/~mail".try_into().unwrap() => Some("~mail".to_string()))]
    #[test_case("dtn://home_net/~tele/sensors/temperature".try_into().unwrap() => Some("~tele/sensors/temperature".to_string()))]
    #[test_case("ipn:23.42".try_into().unwrap() => Some("42".to_string()))]
    #[test_case("ipn:23.0".try_into().unwrap() => None)]
    fn service_part_tests(eid: EndpointID) -> Option<String> {
        eid.service_name()
    }

    #[test_case("dtn:none".try_into().unwrap() ; "when using none endpoint")]
    #[test_case("ipn:23.42".try_into().unwrap() ; "when using ipn address")]
    #[test_case("dtn://node1/incoming".try_into().unwrap() ; "when using dtn address")]
    fn serialize_deserialize_tests(eid: EndpointID) {
        let encoded_eid = serde_cbor::to_vec(&eid).expect("Error serializing packet as cbor.");
        println!("{:02x?}", encoded_eid);
        assert_eq!(
            eid,
            serde_cbor::from_slice(&encoded_eid).expect("Decoding packet failed")
        );
    }

    #[test_case("dtn:none".try_into().unwrap() ; "when using none endpoint")]
    #[test_case("ipn:23.42".try_into().unwrap() ; "when using ipn address")]
    #[test_case("dtn://node1/incoming".try_into().unwrap() ; "when using dtn address")]
    fn json_serialize_deserialize_tests(eid: EndpointID) {
        let encoded_eid = serde_json::to_string(&eid).unwrap();
        assert_eq!(eid, serde_json::from_str(&encoded_eid).unwrap());
    }

    #[test_case(&[130, 1, 108, 47, 47, 110, 111, 100, 101, 49, 47, 116, 101, 115, 116] => "dtn://node1/test"; "when decoding full dtn address")]
    fn test_ser_eid(cbor_eid: &[u8]) -> String {
        let deserialized: EndpointID = serde_cbor::from_slice(cbor_eid).unwrap();
        deserialized.to_string()
    }

    #[test_case(&[130, 1, 97, 120] ; "when decoding dtn address without double slash")]
    #[test_case(&[130, 1, 99, 47, 47, 47] ; "when decoding dtn address with empty node name")]
    #[test_case(&[130, 1, 96] ; "when decoding empty dtn address")]
    #[test_case(&[130, 1, 1] ; "when decoding dtn:none with non-zero value")]
    #[test_case(&[130, 1, 0x3b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff] ; "when decoding dtn:none with -2^64")]
    fn test_ser_eid_invalid(cbor_eid: &[u8]) {
        assert!(serde_cbor::from_slice::<EndpointID>(cbor_eid).is_err());
    }

    #[test_case(EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress("x".into())) ; "when missing double slash")]
    #[test_case(EndpointID::Dtn(ENDPOINT_URI_SCHEME_DTN, DtnAddress("///".into())) ; "when node name is empty")]
    #[test_case(EndpointID::Dtn(ENDPOINT_URI_SCHEME_IPN, DtnAddress("//node1/".into())) ; "when scheme code mismatches")]
    fn validate_dtn_invalid_test(eid: EndpointID) {
        assert!(eid.validate().is_err());
        // accessors must not panic on malformed addresses
        let _ = (eid.node(), eid.node_id(), eid.service_name());
    }

    // RFC 9758
    #[test_case("ipn:977000.100.1" => "ipn:977000.100.1" ; "when using an allocator")]
    #[test_case("ipn:0.23.42" => "ipn:23.42" ; "when naming the default allocator")]
    #[test_case("ipn:!.7" => "ipn:!.7" ; "when naming the local node")]
    #[test_case("ipn:0.4294967295.7" => "ipn:!.7" ; "when naming the local node with digits")]
    #[test_case("ipn:4294967296.1.1" => panics "" ; "when the allocator is 2^32")]
    #[test_case("ipn:1.4294967296.1" => panics "" ; "when the node is 2^32")]
    #[test_case("ipn:1.2.3.4" => panics "" ; "when giving four fields")]
    fn rfc9758_text(eid: &str) -> String {
        EndpointID::try_from(eid).unwrap().to_string()
    }

    #[test]
    fn rfc9758_cbor_forms_are_one_eid() {
        let three = EndpointID::try_from("ipn:977000.100.1").unwrap();
        let bytes = serde_cbor::to_vec(&three).unwrap();
        // [2, [977000, 100, 1]]: three elements for a non-default allocator.
        assert_eq!(
            bytes,
            vec![
                0x82, 0x02, 0x83, 0x1a, 0x00, 0x0e, 0xe8, 0x68, 0x18, 0x64, 0x01
            ]
        );
        assert_eq!(serde_cbor::from_slice::<EndpointID>(&bytes).unwrap(), three);
        // [2, [FQNN, 1]] names the same endpoint (§6.4).
        let fqnn = (977000u64 << 32) | 100;
        let two = serde_cbor::to_vec(&(2u8, (fqnn, 1u64))).unwrap();
        assert_eq!(serde_cbor::from_slice::<EndpointID>(&two).unwrap(), three);
        // The default allocator keeps the two-element form.
        let default = EndpointID::try_from("ipn:23.42").unwrap();
        assert_eq!(
            serde_cbor::to_vec(&default).unwrap(),
            vec![0x82, 0x02, 0x82, 0x17, 0x18, 0x2a]
        );
        // An allocator or node of 2^32 or more in three elements: invalid.
        let bad = serde_cbor::to_vec(&(2u8, (1u64 << 32, 1u64, 1u64))).unwrap();
        assert!(serde_cbor::from_slice::<EndpointID>(&bad).is_err());
    }

    #[test]
    fn rfc9758_accessors() {
        let EndpointID::Ipn(_, addr) = EndpointID::try_from("ipn:977000.100.1").unwrap() else {
            panic!()
        };
        assert_eq!(
            (addr.allocator(), addr.node(), addr.service_number()),
            (977000, 100, 1)
        );
        assert!(!addr.is_local_node());
        let EndpointID::Ipn(_, local) = EndpointID::try_from("ipn:!.7").unwrap() else {
            panic!()
        };
        assert!(local.is_local_node());
        assert_eq!(
            EndpointID::try_from("ipn:977000.100.1").unwrap().node_id(),
            Some("ipn:977000.100.0".into())
        );
    }
}
