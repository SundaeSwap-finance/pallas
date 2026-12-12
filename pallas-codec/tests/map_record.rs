use pallas_codec::minicbor;

#[derive(Debug, PartialEq)]
struct Record {
    amount: u64,
    note: Option<String>,
}

pallas_codec::decode_map_record!(Record,
    0 => amount,
    1 => note,
);

#[test]
fn a_map_with_known_keys_reads_into_its_fields() {
    // {0: 7, 1: "a"}
    let record: Record = minicbor::decode(&hex::decode("a20007016161").unwrap()).unwrap();

    assert_eq!(
        record,
        Record {
            amount: 7,
            note: Some("a".into()),
        }
    );
}

#[test]
fn a_map_with_an_unknown_key_is_refused() {
    // {0: 7, 9: 0}
    let error = minicbor::decode::<Record>(&hex::decode("a200070900").unwrap()).unwrap_err();

    assert!(
        error.to_string().contains("unknown key 9 in Record"),
        "{error}"
    );
}
