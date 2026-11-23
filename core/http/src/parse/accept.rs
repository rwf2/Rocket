use pear::macros::{parser, parse_error};
use pear::combinators::{series, surrounded};

use crate::{Accept, QMediaType};
use crate::parse::checkers::is_whitespace;
use crate::parse::media_type::media_type;

type Input<'a> = pear::input::Pear<pear::input::Cursor<&'a str>>;
type Result<'a, T> = pear::input::Result<T, Input<'a>>;

#[parser]
fn weighted_media_type<'a>(input: &mut Input<'a>) -> Result<'a, QMediaType> {
    let media_type = media_type()?;
    let q = match media_type.params().next() {
        Some((name, value)) if name  == "q" => Some(value),
        _ => None
    };

    let weight = match q {
        Some(value) if value.len() <= 5 => match value.parse::<f32>().ok() {
            Some(q) if q > 1. => parse_error!("q value must be <= 1")?,
            Some(q) if q < 0. => parse_error!("q value must be > 0")?,
            Some(q) => Some(q),
            None => parse_error!("invalid media-type weight")?
        },
        _ => None
    };

    QMediaType(media_type, weight)
}

#[parser]
fn accept<'a>(input: &mut Input<'a>) -> Result<'a, Accept> {
    Accept(series(|i| surrounded(i, weighted_media_type, is_whitespace), ',')?)
}

pub fn parse_accept(input: &str) -> Result<'_, Accept> {
    parse!(accept: Input::new(input))
}

#[cfg(test)]
mod test {
    use crate::MediaType;
    use super::parse_accept;

    macro_rules! assert_parse {
        ($string:expr) => ({
            match parse_accept($string) {
                Ok(accept) => accept,
                Err(e) => panic!("{:?} failed to parse: {}", $string, e)
            }
        });
    }

    macro_rules! assert_parse_eq {
        ($string:expr, [$($mt:expr),*]) => ({
            let expected = vec![$($mt),*];
            let result = assert_parse!($string);
            for (i, wmt) in result.iter().enumerate() {
                assert_eq!(wmt.media_type(), &expected[i]);
            }
        });
    }

    #[test]
    fn check_does_parse() {
        assert_parse!("text/html");
        assert_parse!("*/*, a/b; q=1.0; v=1, application/something, a/b");
        assert_parse!("a/b, b/c");
        assert_parse!("text/*");
        assert_parse!("text/*; q=1");
        assert_parse!("text/*; q=1; level=2");
        assert_parse!("audio/*; q=0.2, audio/basic");
        assert_parse!("text/plain; q=0.5, text/html, text/x-dvi; q=0.8, text/x-c");
        assert_parse!("text/*, text/html, text/html;level=1, */*");
        assert_parse!("text/*;q=0.3, text/html;q=0.7, text/html;level=1, \
               text/html;level=2;q=0.4, */*;q=0.5");
    }

    #[test]
    fn check_parse_eq() {
        assert_parse_eq!("text/html", [MediaType::HTML]);
        assert_parse_eq!("text/html, application/json",
                         [MediaType::HTML, MediaType::JSON]);
        assert_parse_eq!("text/html; charset=utf-8; v=1, application/json",
                         [MediaType::HTML, MediaType::JSON]);
        assert_parse_eq!("text/html, text/html; q=0.1, text/html; q=0.2",
                         [MediaType::HTML, MediaType::HTML, MediaType::HTML]);
    }

    #[test]
    fn check_parse_parts() {
        use crate::header::Source;

        let accept = assert_parse!("a/b;q=0.5, text/html; x=1; y=\"z w\",  c/*");
        let expected = [
            ("a", "b", vec![("q", "0.5")], "a/b; q=0.5", "a/b;q=0.5"),
            ("text", "html", vec![("x", "1"), ("y", "z w")], "text/html; x=1; y=z w",
                "text/html; x=1; y=\"z w\""),
            ("c", "*", vec![], "c/*", "c/*"),
        ];

        assert_eq!(accept.iter().count(), expected.len());
        for (qmt, (top, sub, params, string, source)) in accept.iter().zip(expected) {
            let mt = qmt.media_type();
            assert_eq!(mt.top(), top);
            assert_eq!(mt.sub(), sub);
            assert_eq!(mt.params().map(|(k, v)| (k.as_str(), v)).collect::<Vec<_>>(), params);
            assert_eq!(mt.to_string(), string);
            assert_eq!(mt.source, Source::Custom(source.to_string().into()));
        }

        assert_eq!(accept.to_string(), "a/b; q=0.5, text/html; x=1; y=z w, c/*");
        let ct: crate::ContentType = "text/html; x=1; y=\"z w\"".parse().unwrap();
        assert_eq!((ct.top().as_str(), ct.sub().as_str()), ("text", "html"));
        let ct_params: Vec<_> = ct.params().map(|(k, v)| (k.as_str(), v)).collect();
        assert_eq!(ct_params, [("x", "1"), ("y", "z w")]);
        assert_eq!(ct.to_string(), "text/html; x=1; y=z w");
    }
}
