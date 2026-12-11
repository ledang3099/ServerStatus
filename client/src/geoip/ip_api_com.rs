use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::geoip::do_http_req;
use crate::Args;
use stat_common::server_status::IpInfo;

const SOURCE: &str = "ip-api.com";

#[derive(Debug, Default, Clone, Deserialize, Serialize)]
pub struct IpApiResp {
    pub query: String,

    pub continent: String,
    #[serde(rename = "continentCode")]
    pub continent_code: String,
    pub country: String,
    #[serde(rename = "countryCode")]
    pub country_code: String,
    pub region: String,
    #[serde(rename = "regionName")]
    pub region_name: String,
    pub city: String,

    pub isp: String,
    pub org: String,
    pub r#as: String,
    pub asname: String,

    pub lat: f64,
    pub lon: f64,

    // pub district: String,
    // pub zip: String,
    pub timezone: String,
    // pub status: String,
}

impl From<IpApiResp> for IpInfo {
    fn from(resp: IpApiResp) -> Self {
        IpInfo {
            source: SOURCE.to_string(),
            query: resp.query.clone(),

            continent: resp.continent.clone(),
            country: resp.country.clone(),
            region_name: resp.region_name.clone(),
            city: resp.city.clone(),

            isp: resp.isp.clone(),
            org: resp.org.clone(),
            r#as: resp.r#as.clone(),
            asname: resp.asname.clone(),

            lat: resp.lat,
            lon: resp.lon,

            timezone: resp.timezone,
        }
    }
}

const IP_API_URL:&str = "http://ip-api.com/json?fields=status,message,continent,continentCode,country,countryCode,region,regionName,city,district,zip,lat,lon,timezone,isp,org,as,asname,query";

// Modified in this fork: IPv6-only hosts used to query a forwarding worker run by the upstream
// author. ip-api.com has no IPv6 endpoint, so those hosts now query api.ip.sb (dual stack)
// directly and its fields are mapped onto the same IpInfo.
const IP_SB_URL: &str = "https://api.ip.sb/geoip";

#[derive(Debug, Default, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct IpSbResp {
    pub ip: String,
    pub continent_code: String,
    pub country: String,
    pub region: String,
    pub city: String,
    pub isp: String,
    pub organization: String,
    pub asn: u64,
    pub asn_organization: String,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: String,
}

impl From<IpSbResp> for IpInfo {
    fn from(r: IpSbResp) -> Self {
        IpInfo {
            source: "ip.sb".to_string(),
            query: r.ip,
            continent: r.continent_code,
            country: r.country,
            region_name: r.region,
            city: r.city,
            isp: r.isp,
            org: r.organization,
            r#as: if r.asn > 0 { format!("AS{}", r.asn) } else { String::new() },
            asname: r.asn_organization,
            lat: r.latitude,
            lon: r.longitude,
            timezone: r.timezone,
        }
    }
}

pub async fn get_ip_info(args: &Args) -> Result<IpInfo> {
    if args.ipv6 {
        return do_http_req::<IpSbResp>(IP_SB_URL, args).await;
    }
    do_http_req::<IpApiResp>(IP_API_URL, args).await
}
