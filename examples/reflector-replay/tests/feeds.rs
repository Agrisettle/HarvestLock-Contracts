use kanatoko::testnet;
use soroban_sdk::{symbol_short, vec, BytesN};

mod escrow {
    soroban_sdk::contractimport!(
        file = "../../target/wasm32v1-none/release/harvestlock_escrow.wasm"
    );
}

const FIAT: &str = "CCSSOHTBL3LEWUCBBEB5NJFC2OKFRC74OWEIJIZLRJBGAAU4VMU5NV4W";
const DEX: &str = "CAVLP5DH2GJPZMVO7IJY4CVOD5MWEFTJFVPD2YY2FQXOQHRGHK4D6HLP";
const TOKEN: &str = "CAWH4XMRQL7AJZCXEJVRHHMT6Y7ZPFCQCSKLIFJL3AVIQNC5TSVWKQOR";

#[test]
fn escrow_reads_both_reflector_feeds_offline() {
    testnet()
        .cache("reflector-6304213.json")
        .offline()
        .run(|fork| {
            let env = fork.env();
            assert_eq!(env.ledger().sequence(), 6_304_213);
            fork.mock_all_auths();
            // The release Wasm is over the network's code size limit, which the
            // host also checks on every call. This test covers oracle reads only.
            env.cost_estimate().disable_resource_limits();
            let token = fork.contract(TOKEN);
            let terms = escrow::CommitmentTerms {
                total_amount: 1_000_000,
                advance1_bps: 1500,
                advance2_bps: 1500,
                claim_window_secs: 604800,
                remainder_window_secs: 604800,
                delivery_window_secs: 10368000,
                contracted_quantity: 1000,
                grade_price_bps: vec![env, 10000, 9000, 7500],
                floor_price_per_unit: 0,
                caller_bounty_bps: 0,
                draft_expiry_secs: 0,
                payout_rung: escrow::PayoutRung::Transparent,
                coop_margin_bps: 0,
                wallet_rebind_cooldown_secs: 0,
                departed_member_policy: escrow::DepartedMemberPolicy::ToCooperative,
                member_claim_window_secs: 0,
                kyb_attestor: None,
                attestation_window_secs: 0,
                depeg_loss_bearer: escrow::DepegLossBearer::Cooperative,
                break_clause: escrow::BreakClause {
                    enabled: false,
                    cutoff_status: escrow::Status::Draft,
                    penalty_bps_buyer: 0,
                    penalty_bps_cooperative: 0,
                },
            };
            let meta = escrow::CommitmentMeta {
                crop: symbol_short!("MAIZE"),
                region: symbol_short!("KADUNA"),
                season: 2026,
                agreement_hash: BytesN::from_array(env, &[7; 32]),
            };
            for (provider, price_asset, stellar_asset, expected) in [
                (
                    FIAT,
                    Some(symbol_short!("EUR")),
                    None,
                    107_110_000_000_000_i128,
                ),
                (DEX, None, Some(token.clone()), 46_507_710_525_i128),
            ] {
                let oracle_contract = fork.contract(provider);
                assert_eq!(fork.invoke::<u32>(&oracle_contract, "decimals", ()), 14);
                let config = escrow::OracleConfig {
                    oracle_contract,
                    price_asset,
                    stellar_asset,
                    max_age_secs: 300,
                    denominated_amount: 500_000,
                    secondary_oracle: None,
                    secondary_price_asset: None,
                    secondary_stellar_asset: None,
                    max_divergence_bps: None,
                    twap_records: None,
                    twap_window_secs: None,
                    fx_floor: None,
                    fx_cap: None,
                };
                let id = fork.deploy(escrow::WASM, ());
                let client = escrow::Client::new(env, &id);
                client.initialize(
                    &fork.local_account("buyer"),
                    &fork.local_account("cooperative"),
                    &fork.local_account("warehouse"),
                    &token,
                    &terms,
                    &meta,
                    &Some(config.clone()),
                    &None,
                );
                assert_eq!(client.get_oracle_config(), Some(config));
                let rate = client.oracle_rate();
                assert_eq!(rate.price, expected);
                assert_eq!(rate.timestamp, 1_797_544_500);
                println!("{provider} at {}: {}", rate.timestamp, rate.price);
            }
        })
        .unwrap();
}
