pub fn helper() -> u8 {
    1
}

#[cfg(test)]
mod tests {
    #[test]
    fn req_aaa_001_a_single_id() {}

    #[test]
    fn req_aaa_002_to_004_a_range() {}

    #[test]
    fn req_aaa_005_bbb_001_req_bbb_002_several_ids_across_prefixes() {}
}
