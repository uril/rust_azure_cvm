use crate::azure_rest::{self, VmCreationParams}; 
use azure_identity::DefaultAzureCredential;
use azure_mgmt_network::models::{
    NetworkInterface, NetworkInterfaceIpConfiguration, NetworkInterfaceIpConfigurationPropertiesFormat,
    NetworkInterfacePropertiesFormat, PublicIpAddress, PublicIpAddressPropertiesFormat, 
    Subnet, VirtualNetwork, VirtualNetworkPropertiesFormat, IpAllocationMethod,
    AddressSpace, SubnetPropertiesFormat, SubResource as NetSub, Resource as NetRes,
    PublicIpAddressSku, public_ip_address_sku,
    NetworkSecurityGroup, SecurityRule, SecurityRulePropertiesFormat, 
    NetworkSecurityGroupPropertiesFormat,
    SecurityRuleAccess, 
    SecurityRuleDirection
};
// Protocol is often nested/special, so we keep this import pattern if it works, 
// or if SecurityRuleProtocol exists at top level, we'd use that. 
// Based on previous errors, Protocol seems best imported from the nested module:
use azure_mgmt_network::models::security_rule_properties_format::Protocol as SecurityRuleProtocol;

use azure_mgmt_resources::models::ResourceGroup;
use std::{env, process::exit, sync::Arc, fs};
use base64::{Engine as _, engine::general_purpose};

pub struct AzureContext {
    pub sub_id: String,
    pub rg_name: String,
    pub vm_name: String,
    pub location: String,
    pub zone: Option<String>,
    pub r_cli: azure_mgmt_resources::Client,
    pub n_cli: azure_mgmt_network::Client,
    pub c_cli: azure_mgmt_compute::Client,
    pub creds: Arc<DefaultAzureCredential>, 
}

// Rollback Enum
enum CreatedResource {
    ResourceGroup,
    VirtualNetwork(String),
    PublicIp(String),
    NetworkSecurityGroup(String),
    NetworkInterface(String),
}

impl AzureContext {
    pub fn new() -> anyhow::Result<Self> {
        let sub_id = get_env_or_exit("AZURE_SUBSCRIPTION_ID");
        let rg_name = get_env_or_exit("AZURE_RESOURCE_GROUP");
        let vm_name = get_env_or_exit("AZURE_VM_NAME");
        let location = env::var("AZURE_LOCATION").unwrap_or_else(|_| "eastus".to_string());
        
        let zone = env::var("AZURE_ZONE").ok().filter(|z| !z.is_empty());

        let cred = Arc::new(DefaultAzureCredential::create(Default::default())?);
        
        Ok(Self {
            sub_id, rg_name, vm_name, location, zone,
            r_cli: azure_mgmt_resources::Client::builder(cred.clone()).build()?,
            n_cli: azure_mgmt_network::Client::builder(cred.clone()).build()?,
            c_cli: azure_mgmt_compute::Client::builder(cred.clone()).build()?,
            creds: cred,
        })
    }
}

pub async fn create_and_start(ctx: &AzureContext) -> anyhow::Result<()> {
    let mut created_stack: Vec<CreatedResource> = Vec::new(); // for rollback

    let result = async {
        let zone_vec = ctx.zone.clone().map(|z| vec![z]).unwrap_or_default();

        // 1. Resource Group
        println!("1. Ensuring Resource Group...");
        let rgp = ResourceGroup { 
            location: ctx.location.clone(), 
            id: None, name: None, type_: None, tags: None, properties: None, managed_by: None 
        };
        ctx.r_cli.resource_groups_client().create_or_update(&ctx.rg_name, rgp, &ctx.sub_id).send().await?;
        created_stack.push(CreatedResource::ResourceGroup);

        // 2. VNet
        println!("2. Creating VNet & Subnet...");
        let vn_n = format!("{}-vnet", ctx.vm_name);
        let mut vn = VirtualNetwork::new();
        vn.resource.location = Some(ctx.location.clone());
        vn.properties = Some(VirtualNetworkPropertiesFormat {
            address_space: Some(AddressSpace { address_prefixes: vec!["10.0.0.0/16".into()] }),
            subnets: vec![Subnet { 
                name: Some("default".into()), 
                properties: Some(SubnetPropertiesFormat { address_prefix: Some("10.0.0.0/24".into()), ..Default::default() }), 
                ..Default::default() 
            }], ..Default::default()
        });
        ctx.n_cli.virtual_networks_client().create_or_update(&ctx.rg_name, &vn_n, vn, &ctx.sub_id).send().await?;
        created_stack.push(CreatedResource::VirtualNetwork(vn_n.clone()));

        // 3. Public IP
        println!("3. Creating Public IP...");
        let mut pip_req = PublicIpAddress::new();
        pip_req.resource.location = Some(ctx.location.clone());
        pip_req.zones = zone_vec.clone();
        pip_req.sku = Some(PublicIpAddressSku { 
            name: Some(public_ip_address_sku::Name::Standard), 
            tier: None 
        });
        pip_req.properties = Some(Box::new(PublicIpAddressPropertiesFormat { 
            public_ip_allocation_method: Some(IpAllocationMethod::Static), ..Default::default() 
        }));
        
        let pip_n = format!("{}-pip", ctx.vm_name);
        let p_resp = ctx.n_cli.public_ip_addresses_client().create_or_update(&ctx.rg_name, &pip_n, pip_req, &ctx.sub_id).send().await?;
        let p_res = p_resp.into_body().await?; 
        created_stack.push(CreatedResource::PublicIp(pip_n));

        // 3.5. Create Network Security Group (NSG) with SSH Rule
        println!("3.5. Creating NSG (Allow SSH)...");
        let nsg_n = format!("{}-nsg", ctx.vm_name);
        let mut nsg = NetworkSecurityGroup::new();
        nsg.resource.location = Some(ctx.location.clone());
        
        let ssh_rule_props = SecurityRulePropertiesFormat {
            protocol: SecurityRuleProtocol::Tcp,       
            source_address_prefix: Some("*".to_string()),
            source_port_range: Some("*".to_string()),
            destination_address_prefix: Some("*".to_string()),
            destination_port_range: Some("22".to_string()),
            access: SecurityRuleAccess::Allow,         
            direction: SecurityRuleDirection::Inbound, 
            priority: 1000,                            
            description: Some("Allow SSH".into()),
            
            // Empty Vecs for optional list fields
            source_port_ranges: vec![],
            destination_port_ranges: vec![],
            source_address_prefixes: vec![],
            destination_address_prefixes: vec![],
            source_application_security_groups: vec![],
            destination_application_security_groups: vec![],
            
            provisioning_state: None,
        };

        nsg.properties = Some(NetworkSecurityGroupPropertiesFormat {
            security_rules: vec![SecurityRule {
                name: Some("AllowSSH".into()),
                properties: Some(ssh_rule_props),
                ..Default::default()
            }],
            ..Default::default()
        });

        let nsg_resp = ctx.n_cli.network_security_groups_client().create_or_update(&ctx.rg_name, &nsg_n, nsg, &ctx.sub_id).send().await?;
        let nsg_res = nsg_resp.into_body().await?;
        created_stack.push(CreatedResource::NetworkSecurityGroup(nsg_n));


        // 4. Creating NIC (linked to NSG)
        println!("4. Creating NIC...");
        let sub_id = format!("/subscriptions/{}/resourceGroups/{}/providers/Microsoft.Network/virtualNetworks/{}/subnets/default", ctx.sub_id, ctx.rg_name, vn_n);
        let mut nic_req = NetworkInterface::new();
        nic_req.resource.location = Some(ctx.location.clone());
        nic_req.properties = Some(NetworkInterfacePropertiesFormat {
            // LINK NSG HERE
            network_security_group: Some(NetworkSecurityGroup { 
                resource: NetRes { id: nsg_res.resource.id, ..Default::default() }, 
                ..Default::default() 
            }),
            ip_configurations: vec![NetworkInterfaceIpConfiguration {
                name: Some("ipconfig1".into()),
                properties: Some(NetworkInterfaceIpConfigurationPropertiesFormat {
                    subnet: Some(Subnet { sub_resource: NetSub { id: Some(sub_id) }, ..Default::default() }),
                    public_ip_address: Some(PublicIpAddress { 
                        resource: NetRes { id: p_res.resource.id.clone(), ..Default::default() }, 
                        ..Default::default() 
                    }),
                    ..Default::default()
                }), ..Default::default()
            }], ..Default::default()
        });
        
        let nic_n = format!("{}-nic", ctx.vm_name);
        let n_resp = ctx.n_cli.network_interfaces_client().create_or_update(&ctx.rg_name, &nic_n, nic_req, &ctx.sub_id).send().await?;
        let n_res = n_resp.into_body().await?;
        created_stack.push(CreatedResource::NetworkInterface(nic_n));

        // 5. VM (Raw REST Call via Helper)
        println!("5. Provisioning Confidential VM via Raw API...");
        let admin = get_env_or_exit("AZURE_ADMIN_USERNAME");
        let ssh_key_content = resolve_ssh_key(); 
        let custom_data_encoded = resolve_custom_data();
        let image_urn = get_env_or_exit("AZURE_VM_IMAGE");
        let nic_id = n_res.resource.id.unwrap();

        let params = VmCreationParams {
            sub_id: &ctx.sub_id,
            rg_name: &ctx.rg_name,
            vm_name: &ctx.vm_name,
            location: &ctx.location,
            zones: if zone_vec.is_empty() { None } else { Some(zone_vec) },
            vm_size: "Standard_DC2as_v5",
            admin_username: &admin,
            ssh_key: &ssh_key_content,
            custom_data: custom_data_encoded,
            image_urn: &image_urn,
            nic_id: &nic_id,
            token_credential: ctx.creds.as_ref(), 
        };

        azure_rest::create_confidential_vm_raw(params).await?;

        Ok::<(), anyhow::Error>(())
    }.await;

    // --- ROLLBACK LOGIC ---
    // Needs to be done for any error, but so far mostly happened when creating a CVM.
    if let Err(e) = result {
        eprintln!("\n=== ERROR DETECTED ===");
        eprintln!("{:#?}", e);
        eprintln!("======================\n");
        eprintln!("Initiating Rollback...");
        
        for resource in created_stack.into_iter().rev() {
            match resource {
                CreatedResource::NetworkInterface(name) => {
                    println!("- Deleting NIC: {}", name);
                    let _ = ctx.n_cli.network_interfaces_client().delete(&ctx.rg_name, &name, &ctx.sub_id).send().await;
                }
                CreatedResource::NetworkSecurityGroup(name) => {
                    println!("- Deleting NSG: {}", name);
                    let _ = ctx.n_cli.network_security_groups_client().delete(&ctx.rg_name, &name, &ctx.sub_id).send().await;
                }
                CreatedResource::PublicIp(name) => {
                    println!("- Deleting Public IP: {}", name);
                    let _ = ctx.n_cli.public_ip_addresses_client().delete(&ctx.rg_name, &name, &ctx.sub_id).send().await;
                }
                CreatedResource::VirtualNetwork(name) => {
                    println!("- Deleting VNet: {}", name);
                    let _ = ctx.n_cli.virtual_networks_client().delete(&ctx.rg_name, &name, &ctx.sub_id).send().await;
                }
                CreatedResource::ResourceGroup => {
                    println!("- Deleting Resource Group: {}", ctx.rg_name);
                    let _ = ctx.r_cli.resource_groups_client().delete(&ctx.rg_name, &ctx.sub_id).send().await;
                }
            }
        }
        eprintln!("Rollback complete.");
        exit(1);
    }

    Ok(())
}

// Helpers
pub async fn cleanup(ctx: &AzureContext) -> anyhow::Result<()> {
    println!("Cleaning up RG: {}...", ctx.rg_name);
    ctx.r_cli.resource_groups_client().delete(&ctx.rg_name, &ctx.sub_id).send().await?;
    println!("Cleanup initiated.");
    Ok(())
}

pub async fn reboot(ctx: &AzureContext) -> anyhow::Result<()> {
    ctx.c_cli.virtual_machines_client().restart(&ctx.rg_name, &ctx.vm_name, &ctx.sub_id).send().await?;
    println!("Rebooting...");
    Ok(())
}

pub async fn get_public_ip(ctx: &AzureContext) -> anyhow::Result<()> {
    let v_r = ctx.c_cli.virtual_machines_client().get(&ctx.rg_name, &ctx.vm_name, &ctx.sub_id).send().await?;
    let vm = v_r.into_body().await?;
    let id = vm.properties.unwrap().network_profile.unwrap().network_interfaces[0].sub_resource.id.clone().unwrap();
    let n_r = ctx.n_cli.network_interfaces_client().get(&ctx.rg_name, id.split('/').last().unwrap(), &ctx.sub_id).send().await?;
    let nic = n_r.into_body().await?;
    let p_id = nic.properties.unwrap().ip_configurations[0].properties.as_ref().unwrap()
        .public_ip_address.as_ref().unwrap().resource.id.as_ref().unwrap().clone();
    let p_r = ctx.n_cli.public_ip_addresses_client().get(&ctx.rg_name, p_id.split('/').last().unwrap(), &ctx.sub_id).send().await?;
    let pip = p_r.into_body().await?;
    println!("IP: {}", pip.properties.unwrap().ip_address.unwrap_or_default());
    Ok(())
}

fn get_env_or_exit(k: &str) -> String {
    env::var(k).unwrap_or_else(|_| { eprintln!("Error: {} missing", k); exit(1) })
}

fn resolve_ssh_key() -> String {
    if let Ok(k) = env::var("AZURE_SSH_KEY") {
        if !k.is_empty() { return k; }
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let candidates = vec!["id_rsa.pub", "id_ed25519.pub", "id_ecdsa.pub"];
    for filename in candidates {
        let path = format!("{}/.ssh/{}", home, filename);
        if let Ok(content) = fs::read_to_string(&path) {
            println!("Info: Using local SSH key: {}", path);
            return content.trim().to_string();
        }
    }
    eprintln!("Error: AZURE_SSH_KEY not set and no public keys found in ~/.ssh/");
    exit(1);
}

fn resolve_custom_data() -> Option<String> {
    if let Ok(path) = env::var("AZURE_USER_DATA") {
        if path.is_empty() { return None; }
        match fs::read_to_string(&path) {
            Ok(content) => {
                println!("Info: Loaded User Data from: {}", path);
                Some(general_purpose::STANDARD.encode(content))
            },
            Err(e) => {
                eprintln!("Warning: Failed to read AZURE_USER_DATA file '{}': {}", path, e);
                None
            }
        }
    } else {
        None
    }
}
