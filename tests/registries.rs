use app::sources::{Lookup, ask_whois, parse_whois};
use laravel::time::civil::date;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[laravel::test]
async fn a_registry_can_answer_in_plain_text() -> laravel::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let registry = async {
        let (mut connection, _) = listener.accept().await?;
        let mut question = [0; 12];
        connection.read_exact(&mut question).await?;
        connection
            .write_all(
                b"% Contoh Registry\r\n\
                Domain Name: EXAMPLE.IO\r\n\
                Updated Date: 2026-02-03T10:20:30Z\r\n\
                Creation Date: 2015-03-08T19:12:48Z\r\n\
                Registry Expiry Date: 2027-03-08T19:12:48Z\r\n\
                Registrar: Contoh Registrar\r\n\
                Domain Status: clientTransferProhibited https://icann.org/epp#clientTransferProhibited\r\n\
                Name Server: NS1.EXAMPLE.NET\r\n\
                Name Server: ns2.example.net.\r\n\
                >>> Last update of WHOIS database: 2026-12-24T00:00:00Z <<<\r\n\
                Registrar: Someone Else\r\n",
            )
            .await?;

        std::io::Result::Ok(question)
    };

    let (answer, question) = tokio::join!(ask_whois(address, "example.io"), registry);
    assert_eq!(&question?, b"example.io\r\n");

    let Lookup::Registered(registration) = parse_whois(&answer?) else {
        panic!("the dates should be found");
    };
    assert_eq!(registration.registered_on, Some(date(2015, 3, 8)));
    assert_eq!(registration.expires_on, Some(date(2027, 3, 8)));
    assert_eq!(registration.changed_on, Some(date(2026, 2, 3)));
    assert_eq!(registration.registrar.as_deref(), Some("Contoh Registrar"));
    assert_eq!(registration.status, ["clientTransferProhibited"]);
    assert_eq!(registration.nameservers, ["ns1.example.net", "ns2.example.net"]);

    Ok(())
}

#[laravel::test]
async fn an_answer_in_other_words_is_kept_without_the_people_in_it() {
    let answer = parse_whois(
        "% Terms of use\n\nDomain: example.zz\nRegistrant: Budi\nTech contact: Sari\nMail: budi@example.zz\nStatus: connect\n",
    );

    assert_eq!(answer, Lookup::Text("Domain: example.zz\nStatus: connect".to_owned()));
}
