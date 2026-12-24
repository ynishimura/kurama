//! The start URL of a company's IAM Identity Center as a person pastes it: the URL the AWS tools keep of it, and the region where it says one.

/// What a refused start URL is told.
const NO_START_URL: &str = "This is not the start URL of an IAM Identity Center: one ends in \
                            .awsapps.com/start or has .portal. in it.";
/// The console and the AWS CLI name it beside the start URL. No region is in it.
const ISSUER_URL: &str = "This is the issuer URL. The AWS access portal URL is needed, which the \
                          IAM Identity Center console shows on its Dashboard, under Settings \
                          summary.";
const CHINA: &str = "kurama cannot sign in to the China regions of AWS yet. Run aws configure sso \
                     in another terminal: its profiles are in this list then.";
const NOT_HTTPS: &str = "A start URL begins with https://.";
const NO_REGION: &str = "This is not an AWS region: one looks like eu-west-1.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartUrl {
    /// Without what the browser adds to it.
    pub url: String,
    /// A classic start URL has none.
    pub region: Option<String>,
    /// What tells it from the start URL of another company, for the name of its
    /// `[sso-session]`.
    pub name: String,
}

/// The start URL in `text`, which may be the address of a page behind it. Only
/// the parts AWS documents are kept of it. `Err` says why it is none.
pub fn parse_start_url(text: &str) -> Result<StartUrl, String> {
    let text = text.trim();
    let text = match text.split_once("://") {
        Some((scheme, _)) if !scheme.eq_ignore_ascii_case("https") => {
            return Err(NOT_HTTPS.into());
        }
        Some(_) => text.to_owned(),
        None => format!("https://{text}"),
    };
    let url = url::Url::parse(&text).map_err(|_| NO_START_URL)?;
    let host = url.host_str().unwrap_or_default();
    let path: Vec<&str> = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let known = |path: &str, region: Option<&str>, name: &str| StartUrl {
        url: format!("https://{host}{path}"),
        region: region.map(str::to_owned),
        name: name.to_owned(),
    };
    let labels: Vec<&str> = host.split('.').collect();
    let start = match (labels.as_slice(), path.as_slice()) {
        (["start", region @ .., "us-gov-home", "awsapps", "com"], ["directory", id, ..])
            if region.len() < 2 =>
        {
            known(&format!("/directory/{id}"), region.first().copied(), id)
        }
        ([name, "awsapps", "com"], [] | ["start", ..]) => known("/start", None, name),
        ([name, "portal", region, "app", "aws"], _)
        | ([name, region, "portal", "amazonaws", "com"], _) => known("", Some(region), name),
        (["identitycenter", "amazonaws", "com"], _) => return Err(ISSUER_URL.into()),
        ([.., "cn"], _) => return Err(CHINA.into()),
        _ => return Err(NO_START_URL.into()),
    };
    let is_region = |region: &String| parse_region(region).is_ok();
    if is_name(&start.name) && start.region.as_ref().is_none_or(is_region) {
        Ok(start)
    } else {
        Err(NO_START_URL.into())
    }
}

/// The region a person typed. `Err` says why it is none.
pub fn parse_region(text: &str) -> Result<String, String> {
    let region = text.trim().to_ascii_lowercase();
    let all =
        |part: &str, is_it: fn(&u8) -> bool| !part.is_empty() && part.bytes().all(|b| is_it(&b));
    let is_word = |word: &&str| all(word, u8::is_ascii_lowercase);
    let parts: Vec<&str> = region.split('-').collect();
    match parts.as_slice() {
        [area, words @ .., number]
            if matches!(area.len(), 2 | 4)
                && is_word(area)
                && matches!(words.len(), 1 | 2)
                && words.iter().all(is_word)
                && all(number, u8::is_ascii_digit) =>
        {
            Ok(region)
        }
        _ => Err(NO_REGION.into()),
    }
}

/// Letters, digits and dashes: a section of the file may be called that.
fn is_name(text: &str) -> bool {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
    text.starts_with(|first: char| first.is_ascii_alphanumeric()) && text.chars().all(is_part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> (String, Option<String>, String) {
        let StartUrl { url, region, name } = parse_start_url(text).expect(text);
        (url, region, name)
    }

    #[test]
    fn what_a_person_pastes_is_the_url_the_aws_tools_keep() {
        let corp = ("https://corp.awsapps.com/start".into(), None, "corp".into());
        for pasted in [
            "https://corp.awsapps.com/start",
            "https://corp.awsapps.com/start/",
            "https://corp.awsapps.com/start#/",
            "https://corp.awsapps.com/start/#/?tab=accounts",
            "https://corp.awsapps.com/start#/console?account_id=1&role_name=Reader",
            "https://corp.awsapps.com/start?q=1",
            "https://corp.awsapps.com",
            "https://corp.awsapps.com/#",
            "  corp.awsapps.com/start \n",
            "HTTPS://Corp.AWSapps.com/start",
        ] {
            assert_eq!(parsed(pasted), corp, "{pasted}");
        }
    }

    #[test]
    fn the_region_is_read_where_the_url_has_it() {
        for (pasted, url, region, name) in [
            (
                "https://ssoins-1a2b.portal.eu-west-1.app.aws",
                "https://ssoins-1a2b.portal.eu-west-1.app.aws",
                Some("eu-west-1"),
                "ssoins-1a2b",
            ),
            (
                "ssoins-1a2b.portal.eu-west-1.app.aws/start/#/",
                "https://ssoins-1a2b.portal.eu-west-1.app.aws",
                Some("eu-west-1"),
                "ssoins-1a2b",
            ),
            (
                "https://ssoins-1a2b.us-east-2.portal.amazonaws.com/",
                "https://ssoins-1a2b.us-east-2.portal.amazonaws.com",
                Some("us-east-2"),
                "ssoins-1a2b",
            ),
            (
                "https://start.us-gov-west-1.us-gov-home.awsapps.com/directory/d-9a/#/",
                "https://start.us-gov-west-1.us-gov-home.awsapps.com/directory/d-9a",
                Some("us-gov-west-1"),
                "d-9a",
            ),
            (
                "https://start.us-gov-home.awsapps.com/directory/d-9a",
                "https://start.us-gov-home.awsapps.com/directory/d-9a",
                None,
                "d-9a",
            ),
        ] {
            let expected = (url.into(), region.map(str::to_owned), name.into());
            assert_eq!(parsed(pasted), expected, "{pasted}");
        }
    }

    #[test]
    fn what_is_no_start_url_is_refused_in_one_sentence() {
        for (text, why) in [
            ("http://corp.awsapps.com/start", NOT_HTTPS),
            ("file:///etc/passwd", NOT_HTTPS),
            ("", NO_START_URL),
            ("corp", NO_START_URL),
            ("https://", NO_START_URL),
            ("https://example.com/start", NO_START_URL),
            ("https://awsapps.com/start", NO_START_URL),
            ("https://a.b.awsapps.com/start", NO_START_URL),
            ("https://corp.awsapps.com/console", NO_START_URL),
            ("https://corp.awsapps.com.example.com/start", NO_START_URL),
            ("https://corp.awsapps.com@example.com/start", NO_START_URL),
            ("https://x.portal.nowhere.app.aws", NO_START_URL),
            ("https://x.portal.s3-eu-west-1.app.aws", NO_START_URL),
            ("https://a;b.awsapps.com/start", NO_START_URL),
            ("https://a'b\"c.awsapps.com/start", NO_START_URL),
            ("https://.awsapps.com/start", NO_START_URL),
            ("https://a;b.portal.eu-west-1.app.aws", NO_START_URL),
            (
                "https://identitycenter.amazonaws.com/ssoins-7223abcdefgh",
                ISSUER_URL,
            ),
            ("https://start.home.awsapps.cn/directory/d-9a", CHINA),
            (
                "https://start.cn-north-1.home.awsapps.cn/directory/d-9a",
                CHINA,
            ),
            ("https://start.us-gov-home.awsapps.com/", NO_START_URL),
            (
                "https://start.us-gov-home.awsapps.com/directory/a%0Ab",
                NO_START_URL,
            ),
        ] {
            assert_eq!(parse_start_url(text), Err(why.into()), "{text}");
        }
        for why in [NO_START_URL, NOT_HTTPS, ISSUER_URL, CHINA] {
            assert_eq!(why.lines().count(), 1);
        }
    }

    #[test]
    fn a_region_is_taken_as_a_person_types_it() {
        assert_eq!(parse_region(" EU-West-1 "), Ok("eu-west-1".into()));
        for region in [
            "us-gov-west-1",
            "ap-southeast-12",
            "us-isob-east-1",
            "eusc-de-east-1",
        ] {
            assert_eq!(parse_region(region), Ok(region.into()));
        }
        for text in [
            "",
            "ireland",
            "eu-west",
            "eu west 1",
            "1",
            "-1",
            "eu-west-1\nx = 1",
            "s3-eu-west-1",
            "eu-west-1a",
            "eu-1",
            "eu--1",
            "eu-a-b-c-1",
            "europe-west-1",
        ] {
            assert_eq!(parse_region(text), Err(NO_REGION.into()), "{text:?}");
        }
    }
}
