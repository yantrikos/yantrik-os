//! A crawling download through the proxy's own tunnel, on loopback, with a "second" of 20 ms.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use crate::crawl::{Downloads, Meter, Pace};
use crate::proxy::{splice, Ended};

const QUICK: Pace = Pace { slow: 2_000, fast: 50_000, second: Duration::from_millis(20) };

async fn pair() -> (TcpStream, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (a, b) = tokio::join!(TcpStream::connect(l.local_addr().unwrap()), l.accept());
    (a.unwrap(), b.unwrap().0)
}

/// A tunnel: the program's end, the server's end, and the proxy's two in between.
async fn tunnel() -> (TcpStream, TcpStream, TcpStream, TcpStream) {
    let (program, client) = pair().await;
    let (upstream, server) = pair().await;
    (program, server, client, upstream)
}

/// A server that sends 25 bytes every 5 ms, for ever.
fn crawl(mut server: TcpStream) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while server.write_all(&[7; 25]).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
}

/// One fast download, to its end.
async fn a_fast_one(downloads: &Downloads) {
    let (mut program, mut server, mut client, mut upstream) = tunnel().await;
    let sent = tokio::spawn(async move {
        for _ in 0..10 {
            server.write_all(&vec![1; 200_000]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let read = tokio::spawn(async move {
        let mut got = Vec::new();
        program.read_to_end(&mut got).await.unwrap();
        got.len()
    });
    // The program hangs up only once it has all of it.
    assert_eq!(timeout(Duration::from_secs(20), splice(&mut client, &mut upstream, Some((downloads, Meter::new("files"))))).await.unwrap(), Ended::Done);
    drop((client, upstream));
    sent.await.unwrap();
    assert_eq!(read.await.unwrap(), 2_000_000, "nothing of a fast download is lost");
}

#[tokio::test]
async fn a_crawl_beside_a_fast_download_is_dropped_and_its_program_sees_the_end() {
    let downloads = Downloads::new(QUICK);
    a_fast_one(&downloads).await;
    let (mut program, server, mut client, mut upstream) = tunnel().await;
    let server = crawl(server);
    let read = tokio::spawn(async move {
        let mut got = Vec::new();
        let _ = program.read_to_end(&mut got).await;
        got
    });
    let ended = timeout(Duration::from_secs(20), splice(&mut client, &mut upstream, Some((&downloads, Meter::new("files"))))).await;
    assert_eq!(ended.expect("it goes on for ever"), Ended::Crawled);
    drop((client, upstream));
    let got = timeout(Duration::from_secs(5), read).await.expect("the program hears of it").unwrap();
    assert!(!got.is_empty() && got.iter().all(|b| *b == 7), "what came before the end is whole");
    server.abort();
}

#[tokio::test]
async fn a_slow_answer_that_is_no_download_goes_on() {
    let downloads = Downloads::new(QUICK);
    a_fast_one(&downloads).await;
    let (mut program, server, mut client, mut upstream) = tunnel().await;
    let server = crawl(server);
    let read = tokio::spawn(async move { while program.read(&mut [0; 4096]).await.is_ok_and(|n| n > 0) {} });
    assert!(timeout(Duration::from_millis(1500), splice(&mut client, &mut upstream, None)).await.is_err(), "a model's answer was cut off");
    server.abort();
    read.abort();
}

#[tokio::test]
async fn a_program_that_reads_slowly_is_not_taken_for_a_crawl() {
    let downloads = Downloads::new(QUICK);
    a_fast_one(&downloads).await;
    let (mut program, mut server, mut client, mut upstream) = tunnel().await;
    let server = tokio::spawn(async move { while server.write_all(&[7; 16_384]).await.is_ok() {} });
    let read = tokio::spawn(async move {
        let mut some = [0; 10];
        while program.read(&mut some).await.is_ok_and(|n| n > 0) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let ended = timeout(Duration::from_millis(1500), splice(&mut client, &mut upstream, Some((&downloads, Meter::new("files"))))).await;
    assert!(ended.is_err(), "{ended:?}");
    server.abort();
    read.abort();
}

/// A server that answers each piece it is sent with 9 bytes, as HTTP/2 does to an upload.
#[tokio::test]
async fn an_upload_goes_on() {
    let downloads = Downloads::new(QUICK);
    a_fast_one(&downloads).await;
    let (program, mut server, mut client, mut upstream) = tunnel().await;
    let server = tokio::spawn(async move {
        let mut piece = [0; 4096];
        while server.read(&mut piece).await.is_ok_and(|n| n > 0) {
            if server.write_all(&[9; 9]).await.is_err() {
                break;
            }
        }
    });
    let (mut from, mut to) = program.into_split();
    let sends = tokio::spawn(async move {
        while to.write_all(&[5; 4096]).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let reads = tokio::spawn(async move { while from.read(&mut [0; 64]).await.is_ok_and(|n| n > 0) {} });
    let ended = timeout(Duration::from_millis(1500), splice(&mut client, &mut upstream, Some((&downloads, Meter::new("files"))))).await;
    assert!(ended.is_err(), "{ended:?}");
    for task in [server, sends, reads] {
        task.abort();
    }
}
